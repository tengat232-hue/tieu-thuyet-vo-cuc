//! Connection pool, transaction helper and migrations (BACKEND §6).
//! The app pool only ever uses `database_url`; migrations run with the
//! migrator URL.

use std::borrow::Cow;
use std::time::Duration;

use futures::future::BoxFuture;
use kernel::AppError;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection, PgPool};

use crate::config::Config;

static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

const COUNT: usize = match &MIGRATOR.migrations {
    Cow::Borrowed(all) => all.len(),
    Cow::Owned(_) => 0,
};

/// The versions of the embedded migrations, in ascending order.
pub const VERSIONS: &[i64] = &{
    let mut versions = [0; COUNT];
    if let Cow::Borrowed(all) = &MIGRATOR.migrations {
        let mut i = 0;
        while i < COUNT {
            versions[i] = all[i].version;
            i += 1;
        }
    }
    versions
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Why the database refuses connections. The pool retries a refused connection until
/// its timeout and then no longer knows the reason; one direct attempt gets it.
async fn refusal(options: &PgConnectOptions) -> Option<sqlx::Error> {
    tokio::time::timeout(CONNECT_TIMEOUT, PgConnection::connect_with(options))
        .await
        .ok()?
        .err()
}

#[derive(Clone, Debug)]
pub struct Db(PgPool);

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
            Ok(pool) => return Ok(Self(pool)),
            Err(e @ sqlx::Error::PoolTimedOut) => refusal(&options).await.unwrap_or(e),
            Err(e) => e,
        };
        Err(AppError::internal(error.into()))
    }

    /// # Errors
    /// When the database cannot be reached.
    pub async fn ping(&self) -> Result<(), AppError> {
        let mut conn = self
            .0
            .acquire()
            .await
            .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
        conn.ping()
            .await
            .map_err(|e| AppError::internal(anyhow::Error::from(e)))
    }

    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.0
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
    let mut tx = db
        .pool()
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
    let before: Vec<i64> = applied_versions(&mut conn).await;
    MIGRATOR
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
