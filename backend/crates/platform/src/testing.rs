//! Isolated test databases. VERIFY BRANCH ONLY.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection};
use tokio::sync::OnceCell;

use crate::{Db, migrate};

const TEMPLATE: &str = "vocuc_template";
const LOCK_KEY: i64 = 727_001;

static TEMPLATE_READY: OnceCell<()> = OnceCell::const_new();
static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct TestDb {
    pub db: Db,
    name: String,
}

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL")
        .expect("VOCUC_TEST_DATABASE_URL must be set: integration tests never skip")
}

fn url_for(db: &str) -> String {
    let base = admin_url();
    let base = base.split('?').next().unwrap_or_default().to_owned();
    let cut = base.rfind('/').expect("database URL has a path");
    format!("{}/{db}", &base[..cut])
}

async fn ensure_template() {
    TEMPLATE_READY
        .get_or_init(|| async {
            let mut c = PgConnection::connect(&admin_url())
                .await
                .expect("admin connection");
            sqlx::query("select pg_advisory_lock($1)")
                .bind(LOCK_KEY)
                .execute(&mut c)
                .await
                .expect("lock");
            let exists: bool =
                sqlx::query_scalar("select exists(select 1 from pg_database where datname = $1)")
                    .bind(TEMPLATE)
                    .fetch_one(&mut c)
                    .await
                    .expect("query");
            if !exists {
                sqlx::query(&format!("create database \"{TEMPLATE}\""))
                    .execute(&mut c)
                    .await
                    .expect("create template");
            }
            migrate(&url_for(TEMPLATE)).await.expect("migrate template");
            sqlx::query("select pg_advisory_unlock($1)")
                .bind(LOCK_KEY)
                .execute(&mut c)
                .await
                .expect("unlock");
            c.close().await.expect("close");
        })
        .await;
}

impl TestDb {
    pub async fn new() -> TestDb {
        ensure_template().await;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("vocuc_test_{}_{n}_{nanos}", std::process::id());
        let mut c = PgConnection::connect(&admin_url())
            .await
            .expect("admin connection");
        // CREATE DATABASE ... TEMPLATE fails while another copy reads the template.
        sqlx::query("select pg_advisory_lock($1)")
            .bind(LOCK_KEY)
            .execute(&mut c)
            .await
            .expect("lock");
        let created = sqlx::query(&format!(
            "create database \"{name}\" template \"{TEMPLATE}\""
        ))
        .execute(&mut c)
        .await;
        sqlx::query("select pg_advisory_unlock($1)")
            .bind(LOCK_KEY)
            .execute(&mut c)
            .await
            .expect("unlock");
        created.expect("create test database");
        let _ = c.close().await;
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(5))
            .connect(&url_for(&name))
            .await
            .expect("test database pool");
        TestDb {
            db: Db::from_pool(pool),
            name,
        }
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let name = self.name.clone();
        let admin = admin_url();
        // A separate thread and runtime, so this works in any Tokio runtime.
        let joined = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            rt.block_on(async move {
                let mut c = PgConnection::connect(&admin).await?;
                sqlx::query(&format!("drop database if exists \"{name}\" with (force)"))
                    .execute(&mut c)
                    .await?;
                c.close().await
            })
        })
        .join();
        if let Ok(Err(e)) = joined {
            eprintln!("TestDb drop failed: {e}");
        }
    }
}
