//! Database access. VERIFY BRANCH ONLY.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::AppError;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};

use crate::Config;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub struct Db(PgPool);

impl Db {
    pub async fn connect(cfg: &Config) -> anyhow::Result<Db> {
        let pool = PgPoolOptions::new()
            .max_connections(cfg.db_pool_size)
            .acquire_timeout(Duration::from_secs(5))
            .connect(cfg.database_url.expose())
            .await?;
        Ok(Db(pool))
    }

    pub fn from_pool(pool: PgPool) -> Db {
        Db(pool)
    }

    pub async fn ping(&self) -> anyhow::Result<()> {
        sqlx::query("select 1").execute(&self.0).await?;
        Ok(())
    }

    pub fn pool(&self) -> &PgPool {
        &self.0
    }
}

fn internal(e: sqlx::Error) -> AppError {
    AppError::internal(e.into())
}

pub async fn with_tx<T, F>(db: &Db, f: F) -> Result<T, AppError>
where
    F: for<'c> FnOnce(&'c mut PgConnection) -> BoxFuture<'c, Result<T, AppError>>,
{
    let mut tx = db.0.begin().await.map_err(internal)?;
    let result = f(&mut tx).await;
    match result {
        Ok(v) => {
            tx.commit().await.map_err(internal)?;
            Ok(v)
        }
        Err(e) => {
            let _ = tx.rollback().await;
            Err(e)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrateReport {
    pub applied: Vec<i64>,
}

pub async fn migrate(migrator_url: &str) -> anyhow::Result<MigrateReport> {
    let mut conn = PgConnection::connect(migrator_url).await?;
    let migrator = sqlx::migrate!("../../migrations");
    let has_table: bool =
        sqlx::query_scalar("select to_regclass('public._sqlx_migrations') is not null")
            .fetch_one(&mut conn)
            .await?;
    let before: HashSet<i64> = if has_table {
        sqlx::query_scalar("select version from _sqlx_migrations where success")
            .fetch_all(&mut conn)
            .await?
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };
    migrator.run(&mut conn).await?;
    conn.close().await?;
    let mut applied: Vec<i64> = migrator
        .iter()
        .map(|m| m.version)
        .filter(|v| !before.contains(v))
        .collect();
    applied.sort_unstable();
    Ok(MigrateReport { applied })
}
