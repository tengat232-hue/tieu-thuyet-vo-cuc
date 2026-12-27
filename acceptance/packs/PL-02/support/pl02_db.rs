//! Shared by the acceptance tests of PL-02: a database with the roles and rights of
//! production, and the application's own connection pool as `vocuc_app`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-02/`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use platform::{Config, Db};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgConnection};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn admin() -> PgConnectOptions {
    admin_url().parse().expect("valid test database URL")
}

pub fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

async fn run(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(sql)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// A database made as on the server: `deploy/postgres/init/01-roles.sql` first, then the
/// migrations as `vocuc_migrator`. `db` works with the rights of `vocuc_app` only.
pub struct ProductionDb {
    pub db: Db,
    name: String,
}

impl ProductionDb {
    pub async fn new() -> Self {
        let mut root = admin().connect().await.expect("connect");
        run(
            &mut root,
            "do $$ declare r text; begin
             perform pg_advisory_xact_lock(120012); -- tests run at the same time
             foreach r in array array['vocuc_migrator', 'vocuc_app', 'vocuc_readonly'] loop
                 if not exists (select from pg_roles where rolname = r) then
                     execute format('create role %I', r);
                 end if;
             end loop; end $$",
        )
        .await;
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_acc_pl_02_{}_{unique}", std::process::id());
        run(
            &mut root,
            &format!("create database {name} owner vocuc_migrator"),
        )
        .await;

        // The rights come from the file of the server itself, not from a copy of it.
        let file = repo_root().join("deploy/postgres/init/01-roles.sql");
        let text = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let plain: Vec<&str> = text
            .lines()
            .filter(|l| !l.starts_with("--") && !l.starts_with('\\'))
            .collect();
        let mut conn = admin().database(&name).connect().await.expect("connect");
        let mut rights = 0;
        for statement in plain.join("\n").split(';').map(str::trim) {
            let of_server = ["CREATE ROLE", "ALTER ROLE", "ALTER DATABASE"];
            if !statement.is_empty() && !of_server.iter().any(|s| statement.starts_with(s)) {
                run(&mut conn, statement).await;
                rights += 1;
            }
        }
        assert!(rights >= 7, "only {rights} statements in 01-roles.sql");
        platform::migrate(&url_as(&name, "vocuc_migrator"))
            .await
            .unwrap_or_else(|e| panic!("migrate as vocuc_migrator: {e}: {:?}", e.source));

        // Every effect is one row, so that a second effect is a second row.
        run(
            &mut conn,
            "set role vocuc_migrator;
             create table public.acc_effects (who text not null, what uuid not null);
             reset role",
        )
        .await;

        let settings = HashMap::from([
            ("VOCUC_DATABASE_URL".to_owned(), url_as(&name, "vocuc_app")),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_DB_POOL".to_owned(), "24".to_owned()),
        ]);
        let config = Config::from_map(&settings).expect("valid test config");
        let db = Db::connect(&config).await.expect("connect as vocuc_app");
        let user: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(db.pool())
            .await
            .expect("current user");
        assert_eq!(user, "vocuc_app");
        Self { db, name }
    }

    /// How often `who` had an effect for `what`.
    pub async fn effects(&self, who: &str, what: uuid::Uuid) -> i64 {
        sqlx::query_scalar("select count(*) from public.acc_effects where who = $1 and what = $2")
            .bind(who)
            .bind(what)
            .fetch_one(self.db.pool())
            .await
            .expect("count the effects")
    }

    /// Waits until this many statements of this database wait for a lock.
    pub async fn until_waiting(&self, count: i64) {
        let mut root = admin().connect().await.expect("connect");
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "select count(*) from pg_stat_activity
                 where datname = $1 and wait_event_type = 'Lock'",
            )
            .bind(&self.name)
            .fetch_one(&mut root)
            .await
            .expect("read pg_stat_activity");
            if waiting == count {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{waiting} instead of {count} requests wait for the first one"
            );
            // Polling with a deadline.
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub async fn remove(self) {
        let mut root = admin().connect().await.expect("connect");
        run(
            &mut root,
            &format!("drop database {} with (force)", self.name),
        )
        .await;
    }
}

fn url_as(database: &str, role: &str) -> String {
    let mut url = url::Url::parse(&admin_url()).expect("valid test database URL");
    url.set_path(database);
    url.query_pairs_mut()
        .append_pair("options", &format!("-c role={role}"));
    url.into()
}

/// One effect, in the transaction of the caller.
pub async fn effect(conn: &mut PgConnection, who: &str, what: uuid::Uuid) {
    sqlx::query("insert into public.acc_effects (who, what) values ($1, $2)")
        .bind(who)
        .bind(what)
        .execute(conn)
        .await
        .expect("the effect");
}
