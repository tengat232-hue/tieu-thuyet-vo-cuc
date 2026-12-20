//! Acceptance tests for M0-04 (platform: DB pool, transactions, migrations,
//! schema per module, isolated test databases). Real PostgreSQL only.
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must
//! not change this file. CI installs it from `acceptance/packs/M0-04/` and
//! checks that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (a role that may create databases and
//! roles). Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/platform/Cargo.toml` [dev-dependencies]:
//! `platform = { path = ".", features = ["testing"] }`, tokio.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::time::{Duration, Instant};

use kernel::AppError;
use platform::testing::TestDb;
use platform::{Config, Db, MigrateReport, migrate, with_tx};
use sqlx::{Connection, PgConnection};

const SCHEMAS: [&str; 11] = [
    "identity",
    "catalog",
    "library",
    "community",
    "stats",
    "discovery",
    "moderation",
    "governance",
    "notify",
    "media",
    "platform",
];

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL")
        .expect("VOCUC_TEST_DATABASE_URL must be set: integration tests never skip")
}

/// The same server and credentials, another database.
fn url_for(db: &str) -> String {
    let base = admin_url();
    let base = base.split('?').next().unwrap();
    let cut = base.rfind('/').expect("URL has a path");
    format!("{}/{db}", &base[..cut])
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{prefix}_{}_{nanos}", std::process::id())
}

async fn admin() -> PgConnection {
    PgConnection::connect(&admin_url())
        .await
        .expect("admin connection")
}

async fn db_exists(name: &str) -> bool {
    let mut c = admin().await;
    sqlx::query_scalar::<_, i64>("select count(*) from pg_database where datname = $1")
        .bind(name)
        .fetch_one(&mut c)
        .await
        .unwrap()
        == 1
}

async fn current_db(db: &Db) -> String {
    sqlx::query_scalar::<_, String>("select current_database()")
        .fetch_one(db.pool())
        .await
        .unwrap()
}

fn config(pairs: &[(&str, &str)]) -> Config {
    let mut m: HashMap<String, String> = HashMap::new();
    m.insert("VOCUC_PUBLIC_ORIGIN".into(), "http://localhost:3000".into());
    for (k, v) in pairs {
        m.insert((*k).into(), (*v).into());
    }
    Config::from_map(&m).unwrap_or_else(|e| panic!("config: {:?}", e.problems))
}

async fn count(db: &Db) -> i64 {
    sqlx::query_scalar::<_, i64>("select count(*) from platform.acc_t")
        .fetch_one(db.pool())
        .await
        .unwrap()
}

async fn table(db: &Db) {
    sqlx::query("create table platform.acc_t (x int not null)")
        .execute(db.pool())
        .await
        .unwrap();
}

fn internal(e: sqlx::Error) -> AppError {
    AppError::internal(e.into())
}

mod db {
    use super::*;

    #[tokio::test]
    async fn tx_commits_on_ok() {
        let t = TestDb::new().await;
        table(&t.db).await;
        let r: Result<i64, AppError> = with_tx(&t.db, |c| {
            Box::pin(async move {
                sqlx::query("insert into platform.acc_t (x) values (1), (2)")
                    .execute(&mut *c)
                    .await
                    .map_err(internal)?;
                Ok(7)
            })
        })
        .await;
        assert_eq!(r.unwrap(), 7, "the closure's value is returned");
        assert_eq!(count(&t.db).await, 2, "committed");
    }

    #[tokio::test]
    async fn tx_rolls_back_on_err() {
        let t = TestDb::new().await;
        table(&t.db).await;
        let r: Result<(), AppError> = with_tx(&t.db, |c| {
            Box::pin(async move {
                sqlx::query("insert into platform.acc_t (x) values (1)")
                    .execute(&mut *c)
                    .await
                    .map_err(internal)?;
                Err(AppError::conflict("acc.forced"))
            })
        })
        .await;
        let e = r.unwrap_err();
        assert_eq!(
            e.code, "acc.forced",
            "the closure's error is returned unchanged"
        );
        assert_eq!(e.status, 409);
        assert_eq!(count(&t.db).await, 0, "rolled back");
    }

    #[tokio::test]
    async fn tx_sees_its_own_writes_and_isolates_them() {
        let t = TestDb::new().await;
        table(&t.db).await;
        let pool = t.db.pool().clone();
        let r: Result<(i64, i64), AppError> = with_tx(&t.db, move |c| {
            Box::pin(async move {
                sqlx::query("insert into platform.acc_t (x) values (5)")
                    .execute(&mut *c)
                    .await
                    .map_err(internal)?;
                let inside = sqlx::query_scalar::<_, i64>("select count(*) from platform.acc_t")
                    .fetch_one(&mut *c)
                    .await
                    .map_err(internal)?;
                let outside = sqlx::query_scalar::<_, i64>("select count(*) from platform.acc_t")
                    .fetch_one(&pool)
                    .await
                    .map_err(internal)?;
                Ok((inside, outside))
            })
        })
        .await;
        assert_eq!(
            r.unwrap(),
            (1, 0),
            "one transaction, not autocommit statements"
        );
    }

    #[tokio::test]
    async fn migrate_idempotent() {
        let name = unique("acc_m0_04_mig");
        let mut a = admin().await;
        sqlx::query(&format!("create database \"{name}\""))
            .execute(&mut a)
            .await
            .unwrap();
        // grants go to vocuc_app when that role exists
        sqlx::query("do $$ begin if not exists (select from pg_roles where rolname = 'vocuc_app') then create role vocuc_app nologin; end if; end $$")
            .execute(&mut a)
            .await
            .unwrap();
        let url = url_for(&name);

        let first: MigrateReport = migrate(&url).await.expect("first migration");
        assert!(
            first.applied.contains(&1),
            "0001 applied: {:?}",
            first.applied
        );
        assert!(
            first.applied.windows(2).all(|w| w[0] < w[1]),
            "ascending, no repeats"
        );
        let second = migrate(&url).await.expect("second migration");
        assert!(
            second.applied.is_empty(),
            "idempotent: {:?}",
            second.applied
        );

        let mut c = PgConnection::connect(&url).await.unwrap();
        for s in SCHEMAS {
            let (exists, usage): (bool, bool) = sqlx::query_as(
                "select exists(select 1 from pg_namespace where nspname = $1::text), \
                 coalesce(has_schema_privilege('vocuc_app', $1, 'USAGE'), false)",
            )
            .bind(s)
            .fetch_one(&mut c)
            .await
            .unwrap();
            assert!(exists, "schema {s}");
            assert!(usage, "vocuc_app has USAGE on {s}");
        }
        c.close().await.unwrap();
        sqlx::query(&format!("drop database \"{name}\" with (force)"))
            .execute(&mut a)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn schemas_created() {
        let t = TestDb::new().await;
        let got: Vec<String> =
            sqlx::query_scalar("select schema_name::text from information_schema.schemata")
                .fetch_all(t.db.pool())
                .await
                .unwrap();
        for s in SCHEMAS {
            assert!(
                got.iter().any(|g| g == s),
                "schema {s} missing from {got:?}"
            );
        }
    }

    #[tokio::test]
    async fn app_pool_uses_app_url() {
        let bogus = "postgres://nobody:nothing@127.0.0.1:1/none";
        let good = admin_url();
        let cfg = config(&[
            ("VOCUC_DATABASE_URL", good.as_str()),
            ("VOCUC_DATABASE_MIGRATOR_URL", bogus),
        ]);
        let db = Db::connect(&cfg).await.expect("connects with the app URL");
        db.ping().await.expect("ping");

        let cfg = config(&[
            ("VOCUC_DATABASE_URL", bogus),
            ("VOCUC_DATABASE_MIGRATOR_URL", good.as_str()),
        ]);
        let started = Instant::now();
        let usable = match tokio::time::timeout(Duration::from_secs(15), async {
            match Db::connect(&cfg).await {
                Ok(db) => db.ping().await.is_ok(),
                Err(_) => false,
            }
        })
        .await
        {
            Ok(u) => u,
            Err(_) => panic!("an unreachable database must fail fast (< 15 s), not hang"),
        };
        assert!(
            !usable,
            "the migrator URL must never be used by the app pool"
        );
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[tokio::test]
    async fn ping_detects_lost_database() {
        let name = unique("acc_m0_04_ping");
        let mut a = admin().await;
        sqlx::query(&format!("create database \"{name}\""))
            .execute(&mut a)
            .await
            .unwrap();
        let url = url_for(&name);
        let db = Db::connect(&config(&[("VOCUC_DATABASE_URL", url.as_str())]))
            .await
            .unwrap();
        db.ping().await.expect("ping while the database exists");
        sqlx::query(&format!("drop database \"{name}\" with (force)"))
            .execute(&mut a)
            .await
            .unwrap();
        let r = tokio::time::timeout(Duration::from_secs(15), db.ping())
            .await
            .expect("ping must not hang");
        assert!(r.is_err(), "ping must report a lost database");
    }

    /// Resource budget: the pool never exceeds the configured size
    /// (ALGORITHMS §2: 10 serve / 4 worker).
    #[tokio::test]
    async fn pool_size_from_config() {
        let good = admin_url();
        let db = Db::connect(&config(&[("VOCUC_DATABASE_URL", good.as_str())]))
            .await
            .unwrap();
        assert_eq!(db.pool().options().get_max_connections(), 10);
        let db = Db::connect(&config(&[
            ("VOCUC_DATABASE_URL", good.as_str()),
            ("VOCUC_MODE", "worker"),
        ]))
        .await
        .unwrap();
        assert_eq!(db.pool().options().get_max_connections(), 4);
        let db = Db::connect(&config(&[
            ("VOCUC_DATABASE_URL", good.as_str()),
            ("VOCUC_DB_POOL", "3"),
        ]))
        .await
        .unwrap();
        assert_eq!(db.pool().options().get_max_connections(), 3);
    }
}

mod testing {
    use super::*;

    #[tokio::test]
    async fn parallel_isolated() {
        let (a, b) = tokio::join!(TestDb::new(), TestDb::new());
        let (na, nb) = (current_db(&a.db).await, current_db(&b.db).await);
        assert_ne!(na, nb);
        assert!(
            na.starts_with("vocuc_test_") && nb.starts_with("vocuc_test_"),
            "{na} {nb}"
        );
        sqlx::query("create table platform.acc_iso (x int)")
            .execute(a.db.pool())
            .await
            .unwrap();
        let in_b: Option<String> =
            sqlx::query_scalar("select to_regclass('platform.acc_iso')::text")
                .fetch_one(b.db.pool())
                .await
                .unwrap();
        assert_eq!(in_b, None, "b must not see a's table");
    }

    #[tokio::test]
    async fn dropped_after_use() {
        let t = TestDb::new().await;
        let name = current_db(&t.db).await;
        assert!(db_exists(&name).await);
        drop(t);
        assert!(
            !db_exists(&name).await,
            "{name} must be gone when drop() returns"
        );
    }

    #[tokio::test]
    async fn concurrent_creation() {
        let (a, b, c, d) = tokio::join!(TestDb::new(), TestDb::new(), TestDb::new(), TestDb::new());
        let mut names = Vec::new();
        for t in [&a, &b, &c, &d] {
            names.push(current_db(&t.db).await);
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 4);
        assert!(
            db_exists("vocuc_template").await,
            "template database vocuc_template"
        );
    }

    /// Resource budget: a test database holds at most 5 connections, so many
    /// parallel tests cannot exhaust PostgreSQL's max_connections.
    #[tokio::test]
    async fn small_pool_per_test_db() {
        let t = TestDb::new().await;
        assert!(t.db.pool().options().get_max_connections() <= 5);
    }

    /// Budget from the spec: < 300 ms per database (median of 10, after warm-up).
    #[tokio::test]
    async fn creation_under_300ms() {
        drop(TestDb::new().await);
        let mut times = Vec::new();
        for _ in 0..10 {
            let started = Instant::now();
            let t = TestDb::new().await;
            times.push(started.elapsed());
            drop(t);
        }
        times.sort();
        let median = (times[4] + times[5]) / 2;
        assert!(
            median < Duration::from_millis(300),
            "median {median:?}, all {times:?}"
        );
    }
}
