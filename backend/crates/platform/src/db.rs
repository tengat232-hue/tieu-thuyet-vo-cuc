//! Connection pool, transaction helper and migrations (BACKEND §6).
//! The app pool only ever uses `database_url`; migrations run with the
//! migrator URL.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use kernel::AppError;
use sqlx::pool::PoolConnection;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection, PgPool, Postgres};
use tokio::sync::Mutex;

use crate::config::Config;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Why the database refuses connections. The pool retries a refused connection until
/// its timeout and then no longer knows the reason; one direct attempt gets it.
async fn refusal(options: &PgConnectOptions) -> String {
    match tokio::time::timeout(CONNECT_TIMEOUT, PgConnection::connect_with(options)).await {
        Ok(Ok(_)) => "all connections are in use".to_owned(),
        Ok(Err(error)) => format!("{:#}", anyhow::Error::from(error)),
        Err(_) => "the database does not answer".to_owned(),
    }
}

/// How long a reason is remembered before the next extra attempt (#248).
const REASON_LASTS: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct Db {
    pool: PgPool,
    reason: Arc<Mutex<Option<(Instant, String)>>>,
}

impl fmt::Debug for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Db").finish_non_exhaustive()
    }
}

impl Db {
    /// # Errors
    /// Fails fast (short timeouts) when the database is unreachable, naming the reason.
    pub async fn connect(cfg: &Config) -> Result<Self, AppError> {
        let options: PgConnectOptions = cfg
            .database_url
            .expose()
            .parse()
            .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
        Self::connect_with(options, cfg.db_pool_size).await
    }

    pub(crate) async fn connect_with(
        options: PgConnectOptions,
        pool_size: u32,
    ) -> Result<Self, AppError> {
        let connected = PgPoolOptions::new()
            .max_connections(pool_size)
            .acquire_timeout(CONNECT_TIMEOUT)
            .connect_with(options.clone())
            .await;
        let error = match connected {
            Ok(pool) => {
                return Ok(Self {
                    pool,
                    reason: Arc::default(),
                });
            }
            Err(sqlx::Error::PoolTimedOut) => anyhow::Error::msg(refusal(&options).await),
            Err(e) => e.into(),
        };
        Err(AppError::internal(error))
    }

    /// A connection of the pool, for every handler and job (#248).
    ///
    /// # Errors
    /// Names why the database cannot be reached.
    pub async fn acquire(&self) -> Result<PoolConnection<Postgres>, AppError> {
        let known = self.reason.lock().await.clone();
        if let Some((at, reason)) = known
            && at.elapsed() < REASON_LASTS
        {
            return Err(AppError::internal(anyhow::Error::msg(reason)));
        }
        match self.pool.acquire().await {
            Ok(conn) => Ok(conn),
            Err(sqlx::Error::PoolTimedOut) => {
                let _ = self.reason().await;
                Err(AppError::internal(sqlx::Error::PoolTimedOut.into()))
            }
            Err(e) => {
                *self.reason.lock().await = Some((Instant::now(), e.to_string()));
                Err(AppError::internal(e.into()))
            }
        }
    }

    async fn reason(&self) -> String {
        let mut known = self.reason.lock().await;
        if let Some((at, reason)) = &*known
            && at.elapsed() < REASON_LASTS
        {
            return reason.clone();
        }
        let reason = refusal(&self.pool.connect_options()).await;
        *known = Some((Instant::now(), reason.clone()));
        reason
    }

    /// # Errors
    /// When the database cannot be reached.
    pub async fn ping(&self) -> Result<(), AppError> {
        let mut conn = self.acquire().await?;
        conn.ping()
            .await
            .map_err(|e| AppError::internal(anyhow::Error::from(e)))
    }

    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

/// Run `f` in one transaction: commit on `Ok`, rollback on `Err`,
/// returning the closure's value or error unchanged.
///
/// # Errors
/// The closure's error, or an internal error if the transaction itself fails.
pub async fn with_tx<T, F>(db: &Db, f: F) -> Result<T, AppError>
where
    F: for<'c> FnOnce(&'c mut PgConnection) -> BoxFuture<'c, Result<T, AppError>>,
{
    let mut conn = db.acquire().await?;
    let mut tx = conn
        .begin()
        .await
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    match f(&mut tx).await {
        Ok(value) => {
            tx.commit()
                .await
                .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
            Ok(value)
        }
        Err(error) => {
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}

#[derive(Debug)]
pub struct MigrateReport {
    pub applied: Vec<i64>,
}

/// Run pending migrations with the migrator role; idempotent.
///
/// # Errors
/// When connecting or applying a migration fails.
pub async fn migrate(migrator_url: &str) -> Result<MigrateReport, AppError> {
    let mut conn = PgConnection::connect(migrator_url)
        .await
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    let migrator = sqlx::migrate!("../../migrations");
    let before: Vec<i64> = applied_versions(&mut conn).await;
    migrator
        .run(&mut conn)
        .await
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    let after = applied_versions(&mut conn).await;
    let applied = after.into_iter().filter(|v| !before.contains(v)).collect();
    Ok(MigrateReport { applied })
}

async fn applied_versions(conn: &mut PgConnection) -> Vec<i64> {
    sqlx::query_scalar::<_, i64>(
        "select version from _sqlx_migrations where success order by version",
    )
    .fetch_all(conn)
    .await
    .unwrap_or_default()
}
