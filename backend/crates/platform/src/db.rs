//! Connection pool, transaction helper and migrations (BACKEND §6).
//! The app pool only ever uses `database_url`; migrations run with the
//! migrator URL.

use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use kernel::AppError;
use rand::Rng as _;
use sqlx::migrate::{Migrate as _, MigrateError, Migrator};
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

/// How patient a migration run is. `Default` holds the values of production.
#[derive(Debug, Clone)]
pub struct MigrateLimits {
    /// The longest wait for one lock. Far below `deadlock_timeout` (1 s), so that the
    /// migration gives way and no reader is ended.
    pub lock_timeout: Duration,
    /// The random pause between two attempts, in which waiting readers get through.
    pub pause: RangeInclusive<Duration>,
    /// Counted from the first refusal of a migration.
    pub give_up_after: Duration,
    /// Longer than `deadlock_timeout`: only then does PostgreSQL cancel an autovacuum.
    pub vacuum_lock_timeout: Duration,
}

impl Default for MigrateLimits {
    fn default() -> Self {
        Self {
            lock_timeout: Duration::from_millis(900),
            pause: Duration::from_millis(300)..=Duration::from_millis(700),
            give_up_after: Duration::from_secs(60),
            vacuum_lock_timeout: Duration::from_millis(1500),
        }
    }
}

/// Run pending migrations with the migrator role; idempotent. Gives way to other sessions
/// and tries again (M0-04a).
///
/// # Errors
/// When connecting or applying a migration fails, or when other sessions keep a table
/// locked for too long.
pub async fn migrate(migrator_url: &str) -> Result<MigrateReport, AppError> {
    let migrator = sqlx::migrate!("../../migrations");
    let mut conn = PgConnection::connect(migrator_url)
        .await
        .map_err(internal)?;
    let (result, applied) = apply_pending(&mut conn, &migrator).await;
    result.map_err(internal)?;
    Ok(MigrateReport { applied })
}

fn internal(error: impl Into<anyhow::Error>) -> AppError {
    AppError::internal(error.into())
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// The one loop behind `migrate` and its test door.
pub(crate) async fn run_migrations(
    url: &str,
    migrator: &Migrator,
    limits: &MigrateLimits,
) -> Result<MigrateReport, AppError> {
    if let Some(migration) = migrator.iter().find(|m| m.no_tx) {
        let version = migration.version;
        let reason = format!("migration {version} is marked no-transaction: it cannot be repeated");
        return Err(internal(anyhow::Error::msg(reason)));
    }
    let mut applied = Vec::new();
    let mut attempt = 0_u32;
    let mut first_refusal = Some(Instant::now());
    let mut conn = connect_patiently(url, limits.lock_timeout)
        .await
        .map_err(internal)?;
    loop {
        let (result, done) = apply_pending(&mut conn, migrator).await;
        if !done.is_empty() {
            applied.extend(done);
            first_refusal = None;
        }
        attempt += 1;
        let Err(error) = result else {
            return Ok(MigrateReport { applied });
        };
        let Some((version, sqlstate)) = lock_refusal(&error) else {
            return Err(internal(anyhow::Error::msg("a migration failed")));
        };
        let waited = first_refusal.get_or_insert_with(Instant::now).elapsed();
        let over = waited >= limits.give_up_after;
        let pause = if over {
            Duration::ZERO
        } else {
            rand::thread_rng().gen_range(limits.pause.clone())
        };
        tracing::warn!(
            version,
            attempt,
            sqlstate,
            pause_ms = millis(pause),
            limit_ms = millis(limits.give_up_after),
            "a migration gave way to other sessions"
        );
        if over {
            let seconds = waited.as_secs();
            let tried = format!("gave up after {seconds} s and {attempt} attempts");
            let kept = "other sessions kept its tables locked";
            let end = "nothing of it was applied";
            let reason = match version {
                Some(version) => format!("migration {version}: {kept}; {tried}; {end}"),
                None => format!("a migration: {kept}; {tried}; {end}"),
            };
            return Err(internal(anyhow::Error::from(error).context(reason)));
        }
        ask_vacuums_to_leave(url, limits.vacuum_lock_timeout).await;
        tokio::time::sleep(pause).await;
    }
}

async fn connect_patiently(url: &str, lock_timeout: Duration) -> Result<PgConnection, sqlx::Error> {
    let options: PgConnectOptions = url.parse()?;
    let patience = format!("{}ms", lock_timeout.as_millis());
    PgConnection::connect_with(&options.options([("lock_timeout", patience)])).await
}

/// One attempt, and the migrations it finished itself. Both lists are read under the lock
/// of sqlx, so the work of another run is never in the difference.
async fn apply_pending(
    conn: &mut PgConnection,
    migrator: &Migrator,
) -> (Result<(), MigrateError>, Vec<i64>) {
    if let Err(error) = conn.lock().await {
        return (Err(error), Vec::new());
    }
    let before = applied_versions(conn).await;
    let result = migrator.run(&mut *conn).await;
    let mut done = applied_versions(conn).await;
    done.retain(|version| !before.contains(version));
    (result, done)
}

/// The migration, if known, and the SQL state, when another session was in the way.
fn lock_refusal(error: &MigrateError) -> Option<(Option<i64>, &'static str)> {
    let (error, version) = match error {
        MigrateError::Execute(error) => (error, None),
        MigrateError::ExecuteMigration(error, version) => (error, Some(*version)),
        _ => return None,
    };
    let code = error.as_database_error()?.code()?;
    ["55P03", "40P01", "23505"]
        .into_iter()
        .find(|known| *known == code)
        .map(|known| (version, known))
}

/// PostgreSQL cancels an autovacuum only for a session that has waited for its table for
/// `deadlock_timeout`. Wait that long in a mode that stops neither readers nor writers. A
/// manual VACUUM stays, and some tables belong to others: no error here matters.
async fn ask_vacuums_to_leave(url: &str, lock_timeout: Duration) {
    let Ok(mut conn) = connect_patiently(url, lock_timeout).await else {
        return;
    };
    let tables: Vec<String> = sqlx::query_scalar(
        "select distinct format('%I.%I', n.nspname, c.relname)
         from pg_locks l
             join pg_class c on c.oid = l.relation
             join pg_namespace n on n.oid = c.relnamespace
         where l.locktype = 'relation' and l.granted
             and l.mode = 'ShareUpdateExclusiveLock' and l.pid <> pg_backend_pid()
             and l.database = (select oid from pg_database where datname = current_database())",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap_or_default();
    for table in tables {
        let Ok(mut tx) = conn.begin().await else {
            return;
        };
        let lock = format!("lock table {table} in access exclusive mode");
        let _ = sqlx::query(&lock).execute(&mut *tx).await;
        let _ = tx.rollback().await;
    }
    let _ = conn.close().await;
}

async fn applied_versions(conn: &mut PgConnection) -> Vec<i64> {
    sqlx::query_scalar::<_, i64>(
        "select version from _sqlx_migrations where success order by version",
    )
    .fetch_all(conn)
    .await
    .unwrap_or_default()
}
