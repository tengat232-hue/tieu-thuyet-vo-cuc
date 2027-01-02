//! Fast isolated test databases (WORKFLOW §5): one database per test,
//! cloned from the migrated template `vocuc_template`, dropped on Drop.
//!
//! Lesson from the M0-05 pack hang (2026-12-20): every wait here has a
//! deadline, and Drop never closes the pool — closing waits for tasks
//! that may need the very runtime thread Drop is blocking (deadlock in
//! a current-thread runtime). `DROP DATABASE ... WITH (FORCE)` lets
//! PostgreSQL terminate the pool's connections instead.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kernel::AppError;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, PgConnection};
use tokio::sync::OnceCell;

pub use crate::db::MigrateLimits;
use crate::db::{Db, MigrateReport, migrate, run_migrations};

const TEMPLATE: &str = "vocuc_template";
static COUNTER: AtomicU64 = AtomicU64::new(0);
static TEMPLATE_READY: OnceCell<()> = OnceCell::const_new();

/// `platform::migrate` with other migrations and other limits: the same code (M0-04a).
///
/// # Errors
/// As `platform::migrate`.
pub async fn migrate_with(
    url: &str,
    migrator: &Migrator,
    limits: &MigrateLimits,
) -> Result<MigrateReport, AppError> {
    run_migrations(url, migrator, limits).await
}

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL")
        .expect("VOCUC_TEST_DATABASE_URL must be set for integration tests")
}

fn url_with_database(base: &str, database: &str) -> PgConnectOptions {
    let mut options: PgConnectOptions = base.parse().expect("valid test database URL");
    options = options.database(database);
    options
}

async fn ensure_template(admin: &str) {
    TEMPLATE_READY
        .get_or_init(|| async {
            let mut conn =
                tokio::time::timeout(Duration::from_secs(10), PgConnection::connect(admin))
                    .await
                    .expect("connect to test database server: timed out")
                    .expect("connect to test database server");
            let exists: bool =
                sqlx::query_scalar("select exists(select 1 from pg_database where datname = $1)")
                    .bind(TEMPLATE)
                    .fetch_one(&mut conn)
                    .await
                    .expect("check template existence");
            if !exists {
                // Concurrent test processes may race; ignore duplicate.
                let _ = sqlx::query(&format!("create database {TEMPLATE}"))
                    .execute(&mut conn)
                    .await;
            }
            drop(conn);
            let template_url = {
                let mut url = url::Url::parse(admin).expect("valid test database URL");
                url.set_path(&format!("/{TEMPLATE}"));
                url.to_string()
            };
            tokio::time::timeout(Duration::from_secs(15), migrate(&template_url))
                .await
                .expect("migrate template database: timed out")
                .expect("migrate template database");
        })
        .await;
}

pub struct TestDb {
    pub db: Db,
    name: String,
    admin: String,
}

impl TestDb {
    /// Create a fresh database cloned from the template.
    ///
    /// # Panics
    /// When `VOCUC_TEST_DATABASE_URL` is missing or the server is unreachable.
    pub async fn new() -> Self {
        let admin = admin_url();
        ensure_template(&admin).await;
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_test_{}_{unique}", std::process::id());
        let mut conn = tokio::time::timeout(Duration::from_secs(10), PgConnection::connect(&admin))
            .await
            .expect("connect to test database server: timed out")
            .expect("connect to test database server");
        tokio::time::timeout(
            Duration::from_secs(10),
            sqlx::query(&format!("create database {name} template {TEMPLATE}")).execute(&mut conn),
        )
        .await
        .expect("create test database from template: timed out")
        .expect("create test database from template");
        drop(conn);
        let db = Db::connect_with(url_with_database(&admin, &name), 5)
            .await
            .expect("connect to test database");
        Self { db, name, admin }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // The database must be gone before drop returns, even inside a
        // current-thread runtime: run the drop on a dedicated thread with
        // its own runtime.
        let admin = std::mem::take(&mut self.admin);
        let name = std::mem::take(&mut self.name);
        let handle = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("drop runtime");
            runtime.block_on(async move {
                // WITH (FORCE) terminates pool connections; closing the
                // pool here deadlocks against the Db held by the caller.
                for _ in 0..10 {
                    let attempt = async {
                        let options: PgConnectOptions = admin
                            .parse::<PgConnectOptions>()
                            .expect("admin url")
                            .ssl_mode(sqlx::postgres::PgSslMode::Disable)
                            .statement_cache_capacity(0);
                        let mut conn = options.connect().await?;
                        sqlx::query(&format!("drop database if exists {name} with (force)"))
                            .execute(&mut conn)
                            .await
                    };
                    if tokio::time::timeout(std::time::Duration::from_secs(5), attempt)
                        .await
                        .is_ok_and(|r| r.is_ok())
                    {
                        break;
                    }
                }
            });
        });
        let _ = handle.join();
    }
}
