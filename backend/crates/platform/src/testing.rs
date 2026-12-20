//! Minimal `TestDb` for M0-05 verify branch (DO NOT MERGE).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection};
use tokio::sync::OnceCell;

use crate::Db;

static COUNTER: AtomicU64 = AtomicU64::new(0);
static TEMPLATE: OnceCell<()> = OnceCell::const_new();

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_for(db_name: &str) -> String {
    let base = admin_url();
    let base = base.split('?').next().unwrap_or(&base);
    let cut = base.rfind('/').expect("URL has a path");
    format!("{}/{db_name}", &base[..cut])
}

async fn ensure_template() {
    TEMPLATE
        .get_or_init(|| async {
            let mut admin = tokio::time::timeout(
                Duration::from_secs(10),
                PgConnection::connect(&admin_url()),
            )
            .await
            .expect("admin connect timeout")
            .expect("admin connect");
            let exists: i64 = tokio::time::timeout(
                Duration::from_secs(10),
                sqlx::query_scalar("select count(*) from pg_database where datname = $1")
                    .bind("vocuc_template")
                    .fetch_one(&mut admin),
            )
            .await
            .expect("check template timeout")
            .expect("check template");
            if exists > 0 {
                tokio::time::timeout(
                    Duration::from_secs(10),
                    sqlx::query("drop database vocuc_template with (force)").execute(&mut admin),
                )
                .await
                .expect("drop stale template timeout")
                .expect("drop stale template");
            }
            tokio::time::timeout(
                Duration::from_secs(10),
                sqlx::query("create database vocuc_template").execute(&mut admin),
            )
            .await
            .expect("create template timeout")
            .expect("create template");
            let tpl_url = url_for("vocuc_template");
            let pool = tokio::time::timeout(
                Duration::from_secs(10),
                PgPoolOptions::new().max_connections(2).connect(&tpl_url),
            )
            .await
            .expect("connect template timeout")
            .expect("connect template");
            tokio::time::timeout(
                Duration::from_secs(15),
                sqlx::migrate!("../../migrations").run(&pool),
            )
            .await
            .expect("migrate template timeout")
            .expect("migrate template");
            let _ = tokio::time::timeout(Duration::from_secs(10), pool.close()).await;
            let _ = tokio::time::timeout(Duration::from_secs(10), admin.close()).await;
        })
        .await;
}

pub struct TestDb {
    pub db: Db,
    pool_opt: Option<sqlx::PgPool>,
    name: String,
}

impl TestDb {
    pub async fn new() -> Self {
        ensure_template().await;
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_test_{}_{seq}", std::process::id());
        let mut admin = tokio::time::timeout(
            Duration::from_secs(10),
            PgConnection::connect(&admin_url()),
        )
        .await
        .expect("admin connect timeout")
        .expect("admin connect");
        tokio::time::timeout(
            Duration::from_secs(10),
            sqlx::query(&format!(
                "create database \"{name}\" template vocuc_template"
            ))
            .execute(&mut admin),
        )
        .await
        .expect("clone template timeout")
        .expect("clone template");
        let _ = tokio::time::timeout(Duration::from_secs(10), admin.close()).await;
        let pool = tokio::time::timeout(
            Duration::from_secs(10),
            PgPoolOptions::new()
                .max_connections(5)
                .acquire_timeout(Duration::from_secs(10))
                .connect(&url_for(&name)),
        )
        .await
        .expect("connect test db timeout")
        .expect("connect test db");
        Self {
            db: Db::from_pool(pool.clone()),
            pool_opt: Some(pool),
            name,
        }
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        if let Some(pool) = self.pool_opt.take() {
            let name = self.name.clone();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("drop runtime");
                rt.block_on(async move {
                    if tokio::time::timeout(Duration::from_secs(10), pool.close())
                        .await
                        .is_err()
                    {
                        eprintln!("warning: TestDb::drop timed out closing pool for {name}");
                    }
                    if let Ok(Ok(mut admin)) = tokio::time::timeout(
                        Duration::from_secs(10),
                        PgConnection::connect(&admin_url()),
                    )
                    .await
                    {
                        if tokio::time::timeout(
                            Duration::from_secs(10),
                            sqlx::query(&format!(
                                "drop database if exists \"{name}\" with (force)"
                            ))
                            .execute(&mut admin),
                        )
                        .await
                        .is_err()
                        {
                            eprintln!("warning: TestDb::drop timed out dropping database {name}");
                        }
                        let _ = tokio::time::timeout(Duration::from_secs(10), admin.close()).await;
                    }
                });
            })
            .join()
            .expect("drop thread");
        }
    }
}
