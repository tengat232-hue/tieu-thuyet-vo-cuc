//! Acceptance tests for M0-12a (read partitions under the least-privilege role).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-12a/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use kernel::ChapterId;
use platform::testing::TestDb;
use platform::{Config, Db};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, PgConnection};
use stats::api::{ViewerKey, ensure_partitions, flush};
use time::Date;
use time::macros::date;
use uuid::Uuid;

const PASSWORD: &str = "acc-m0-12a";
const TODAY: Date = date!(2026 - 12 - 20);
static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin() -> PgConnectOptions {
    std::env::var("VOCUC_TEST_DATABASE_URL")
        .expect("VOCUC_TEST_DATABASE_URL must be set")
        .parse()
        .expect("valid test database URL")
}

async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::query(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// A database prepared as in production: roles and default privileges first
/// (`deploy/postgres/init/01-roles.sql`), then the migrations.
struct ProductionDb {
    name: String,
    app: Db,
}

impl ProductionDb {
    async fn new() -> Self {
        let mut root = admin().connect().await.unwrap();
        for role in ["vocuc_app", "acc_other"] {
            run(
                &mut root,
                &format!(
                    "do $$ begin
                     perform pg_advisory_xact_lock(120012); -- tests run at the same time
                     begin
                         create role {role} login password '{PASSWORD}';
                     exception when duplicate_object then
                         alter role {role} login password '{PASSWORD}';
                     end;
                     end $$"
                ),
            )
            .await;
        }
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_acc_m0_12a_{}_{unique}", std::process::id());
        run(&mut root, &format!("create database {name}")).await;
        let owner = admin().database(&name);
        let mut conn = owner.connect().await.unwrap();
        run(
            &mut conn,
            "alter default privileges grant select, insert, update, delete on tables to vocuc_app",
        )
        .await;
        platform::migrate(owner.to_url_lossy().as_str())
            .await
            .unwrap();
        run(&mut conn, "grant usage on schema stats to acc_other").await;
        let app = Self::connect(&name, "vocuc_app").await;
        Self { name, app }
    }

    async fn connect(name: &str, role: &str) -> Db {
        let url = admin()
            .database(name)
            .username(role)
            .password(PASSWORD)
            .to_url_lossy();
        let env = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url.to_string()),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "http://localhost".to_owned(),
            ),
        ]);
        let db = Db::connect(&Config::from_map(&env).unwrap()).await.unwrap();
        let user: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(user, role);
        db
    }

    async fn drop(self) {
        self.app.pool().close().await;
        let mut root = admin().connect().await.unwrap();
        run(
            &mut root,
            &format!("drop database {} with (force)", self.name),
        )
        .await;
        root.close().await.unwrap();
    }
}

async fn days(db: &Db) -> Vec<String> {
    sqlx::query_scalar(
        "select substring(pg_get_expr(c.relpartbound, c.oid) from $$FROM \\('([0-9-]+)'$$)
         from pg_inherits i join pg_class c on c.oid = i.inhrelid
         where i.inhparent = 'stats.read_dedupe'::regclass order by 1",
    )
    .fetch_all(db.pool())
    .await
    .unwrap()
}

mod partition {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn app_role_rotates_and_flushes() {
        let t = ProductionDb::new().await;
        ensure_partitions(&t.app, TODAY).await.unwrap();
        ensure_partitions(&t.app, TODAY).await.unwrap();
        assert_eq!(
            days(&t.app).await,
            ["2026-12-20", "2026-12-21", "2026-12-22"]
        );
        let batch = vec![(
            TODAY,
            ViewerKey([7; 16]),
            ChapterId::from_uuid(Uuid::now_v7()),
        )];
        let report = flush(&t.app, batch).await.unwrap();
        assert_eq!((report.received, report.dropped_unknown), (1, 1));
        run(
            &mut t.app.pool().acquire().await.unwrap(),
            "insert into stats.read_dedupe values ('2026-12-22', '\\x01', gen_random_uuid())",
        )
        .await;

        ensure_partitions(&t.app, date!(2026 - 12 - 22))
            .await
            .unwrap();
        assert_eq!(
            days(&t.app).await,
            [
                "2026-12-20", // ends on the 21st, one day after the limit
                "2026-12-21",
                "2026-12-22",
                "2026-12-23",
                "2026-12-24"
            ]
        );
        ensure_partitions(&t.app, date!(2026 - 12 - 23))
            .await
            .unwrap();
        assert_eq!(days(&t.app).await.first().unwrap(), "2026-12-21");
        let kept: i64 = sqlx::query_scalar("select count(*) from stats.read_dedupe")
            .fetch_one(t.app.pool())
            .await
            .unwrap();
        assert_eq!(kept, 1, "rows of a kept day survive");
        t.drop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn app_role_has_no_ddl() {
        let t = ProductionDb::new().await;
        ensure_partitions(&t.app, TODAY).await.unwrap();
        for sql in [
            "create table stats.acc_mine (id int)",
            "drop table stats.read_dedupe_2026_12_20",
            "alter table stats.read_dedupe add column x int",
        ] {
            let e = sqlx::query(sql).execute(t.app.pool()).await.expect_err(sql);
            let code = e.as_database_error().and_then(|d| d.code()).unwrap();
            assert_eq!(code, "42501", "{sql}: {e}");
        }
        t.drop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn other_roles_cannot_call() {
        let t = ProductionDb::new().await;
        let other = ProductionDb::connect(&t.name, "acc_other").await;
        let e = sqlx::query("select stats.ensure_read_partitions('2099-01-01')")
            .execute(other.pool())
            .await
            .expect_err("the function drops tables");
        let code = e.as_database_error().and_then(|d| d.code()).unwrap();
        assert_eq!(code, "42501", "{e}");
        other.pool().close().await;
        t.drop().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_calls_succeed() {
        let t = TestDb::new().await;
        for round in 0..5 {
            let today = TODAY + time::Duration::days(10 * round);
            let calls = (0..8).map(|_| {
                let db = t.db.clone();
                tokio::spawn(async move { ensure_partitions(&db, today).await })
            });
            for call in calls.collect::<Vec<_>>() {
                call.await.unwrap().unwrap();
            }
            assert_eq!(days(&t.db).await.len(), 3, "round {round}");
        }
    }
}

mod flush_order {
    use super::*;

    const CHAPTERS: usize = 300;
    const ROUNDS: u8 = 12;
    const WRITERS: u8 = 4;

    /// Three published stories with 100 chapters each.
    async fn publish(db: &Db) -> Vec<ChapterId> {
        let mut conn = db.pool().acquire().await.unwrap();
        run(
            &mut conn,
            "insert into catalog.author_profiles (user_id, pen_name)
             values ('00000000-0000-7000-8000-000000000001', 'tac-gia')",
        )
        .await;
        run(
            &mut conn,
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, last_chapter_at)
             select gen_random_uuid(), 'truyen-' || n, '00000000-0000-7000-8000-000000000001',
                 'Truyện ' || n, 'approved', 100, now()
             from generate_series(1, 3) n",
        )
        .await;
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "insert into catalog.chapters (id, story_id, number, draft_order, title, state,
                 published_at, word_count)
             select gen_random_uuid(), s.id, n, n, 'Chương ' || n, 'published', now(), 100
             from catalog.stories s, generate_series(1, 100) n returning id",
        )
        .fetch_all(&mut *conn)
        .await
        .unwrap();
        assert_eq!(ids.len(), CHAPTERS);
        ids.into_iter().map(ChapterId::from_uuid).collect()
    }

    /// Two processes flush at the same moment and share popular chapters (#186). Every
    /// writer has one viewer of its own and one that all writers report, and each hands
    /// its rows over in another order. Without one fixed lock order PostgreSQL ends one
    /// of the transactions with "deadlock detected", and its reads are lost.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_flushes_never_deadlock() {
        let t = TestDb::new().await;
        ensure_partitions(&t.db, TODAY).await.unwrap();
        let chapters = publish(&t.db).await;
        for round in 0..ROUNDS {
            let gate = std::sync::Arc::new(tokio::sync::Barrier::new(usize::from(WRITERS)));
            let mut writers = Vec::new();
            for writer in 0..WRITERS {
                let mut own = [round; 16];
                own[0] = writer;
                let mut shared = [round; 16];
                shared[0] = 0xff;
                let mut batch: Vec<_> = chapters
                    .iter()
                    .flat_map(|c| {
                        [
                            (TODAY, ViewerKey(own), *c),
                            (TODAY, ViewerKey(shared), *c),
                        ]
                    })
                    .collect();
                match writer {
                    0 => {}
                    1 => batch.reverse(),
                    w => batch.rotate_left(usize::from(w) * 151),
                }
                let (db, gate) = (t.db.clone(), std::sync::Arc::clone(&gate));
                writers.push(tokio::spawn(async move {
                    gate.wait().await;
                    flush(&db, batch).await
                }));
            }
            let mut new_reads = 0;
            for (writer, task) in writers.into_iter().enumerate() {
                let report = task.await.unwrap();
                new_reads += report
                    .unwrap_or_else(|e| panic!("round {round}, writer {writer}: {e:?}"))
                    .new_reads;
            }
            assert_eq!(new_reads, CHAPTERS * (usize::from(WRITERS) + 1), "round {round}");
        }
        let each = i64::from(ROUNDS) * (i64::from(WRITERS) + 1);
        for (table, rows, reads) in [
            ("chapter_stats_daily", CHAPTERS as i64, each),
            ("story_stats_daily", 3, each * 100),
        ] {
            let found: (i64, i64, i64) = sqlx::query_as(&format!(
                "select count(*), min(reads)::bigint, max(reads)::bigint from stats.{table}"
            ))
            .fetch_one(t.db.pool())
            .await
            .unwrap();
            assert_eq!(found, (rows, reads, reads), "{table}");
        }
    }
}
