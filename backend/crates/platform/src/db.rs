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

use crate::config::Config;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a found reason is remembered for everybody (OP-02).
const REASON_LIVES: Duration = Duration::from_secs(10);

/// Why the database refuses connections. The pool gives up after its timeout
/// and then no longer knows the reason; one direct attempt gets it.
async fn refusal(options: &PgConnectOptions) -> Option<sqlx::Error> {
    tokio::time::timeout(CONNECT_TIMEOUT, PgConnection::connect_with(options))
        .await
        .ok()?
        .err()
}

/// The reason of the last extra attempt, and when it was made. The lock is
/// held during the attempt, so everybody who waits at that moment shares it.
#[derive(Default)]
struct Reason {
    found: tokio::sync::Mutex<Option<(Instant, String)>>,
}

impl Reason {
    /// The reason nobody got a connection: remembered for ten seconds, then
    /// one extra attempt finds it again for all who wait.
    async fn why(&self, options: &PgConnectOptions) -> String {
        let mut found = self.found.lock().await;
        if let Some((at, reason)) = &*found
            && at.elapsed() < REASON_LIVES
        {
            return reason.clone();
        }
        let started = Instant::now();
        let reason = match tokio::time::timeout(
            CONNECT_TIMEOUT,
            PgConnection::connect_with(options),
        )
        .await
        {
            // The database answers; the pool is simply full.
            Ok(Ok(conn)) => {
                let _ = conn.close().await;
                "all connections are in use".to_owned()
            }
            Ok(Err(e)) => format!("{e}"),
            Err(_elapsed) => "the database did not answer within 5 s".to_owned(),
        };
        *found = Some((started, reason.clone()));
        reason
    }
}

#[derive(Clone)]
pub struct Db {
    pool: PgPool,
    options: Arc<PgConnectOptions>,
    reason: Arc<Reason>,
}

impl fmt::Debug for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The options hold the password; never print them.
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
        let pool = match connected {
            Ok(pool) => pool,
            Err(e @ sqlx::Error::PoolTimedOut) => {
                let error = refusal(&options).await.unwrap_or(e);
                return Err(AppError::internal(error.into()));
            }
            Err(e) => return Err(AppError::internal(e.into())),
        };
        Ok(Self {
            pool,
            options: Arc::new(options),
            reason: Arc::new(Reason::default()),
        })
    }

    /// A connection from the pool, or the reason there is none (OP-02).
    /// Every handler, job and background task takes its connection here:
    /// the pool gives up after 5 s without knowing why, so one extra
    /// attempt finds the reason for everybody and it is remembered for
    /// 10 s. A free connection is always given out at once, whatever is
    /// remembered.
    ///
    /// # Errors
    /// An internal error whose cause names the reason.
    pub async fn acquire(&self) -> Result<PoolConnection<Postgres>, AppError> {
        match self.pool.acquire().await {
            Ok(conn) => Ok(conn),
            Err(sqlx::Error::PoolTimedOut) => {
                let reason = self.reason.why(&self.options).await;
                Err(AppError::internal(anyhow::anyhow!(reason)))
            }
            Err(e) => Err(AppError::internal(anyhow::Error::from(e))),
        }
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
