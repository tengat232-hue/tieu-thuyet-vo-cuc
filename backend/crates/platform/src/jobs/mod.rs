//! Durable job queue in PostgreSQL (M0-05, ADR-009): enqueue in the
//! caller's transaction, claim with `FOR UPDATE SKIP LOCKED`, retry
//! with full-jitter back-off, dead-letter after `max_attempts`.
//! A scheduler enqueues periodic jobs once per time slot, even with
//! several scheduler instances: `platform.schedule_slots` remembers the
//! last slot of each schedule (M0-05a).
//!
//! `attempts` grows at claim and is the fencing token: a worker that
//! lost its lease can no longer change the job. A job whose worker
//! disappears `MAX_LOST_RUNS` times goes dead (M0-05a).

use std::any::Any;
use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static JITTER_COUNTER: AtomicU64 = AtomicU64::new(0);
use std::time::Duration;

use anyhow::anyhow;
use futures::FutureExt;
use kernel::{AppError, Clock, SystemClock, Timestamp};
use sqlx::PgConnection;
use tokio_util::sync::CancellationToken;

use crate::db::{Db, with_tx};
use crate::module::Registry;
use crate::state::Ports;

pub const CLEANUP_JOB_KIND: &str = "jobs.cleanup";

/// Priority lane of a job kind (PL-01, ALGORITHMS-R1 section 2), stored as
/// 0, 1, 2 in `platform.jobs.lane`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Urgent,
    Normal,
    Heavy,
}

impl Lane {
    fn stored(self) -> i16 {
        match self {
            Self::Urgent => 0,
            Self::Normal => 1,
            Self::Heavy => 2,
        }
    }
}

/// Job kind to lane; every kind not listed here is `Normal`. Further kinds
/// are added when they exist.
pub const LANES: &[(&str, Lane)] = &[
    ("catalog.revalidate_pages", Lane::Urgent),
    ("catalog.refresh", Lane::Urgent),
    ("media.process", Lane::Heavy),
];

fn lane_of(kind: &str) -> Lane {
    LANES
        .iter()
        .find(|(listed, _)| *listed == kind)
        .map_or(Lane::Normal, |(_, lane)| *lane)
}

/// The lanes one worker slot may claim (PL-01): with 3 or more slots, slot 0
/// takes only urgent jobs, slot 1 takes every lane (so at most one heavy job
/// runs), the others take urgent and normal jobs. With 1 or 2 slots, the
/// first takes every lane and the second never takes a heavy job.
fn slot_lanes(concurrency: usize, slot: usize) -> &'static [i16] {
    match (concurrency, slot) {
        (0 | 1, _) | (2, 0) | (3.., 1) => &[0, 1, 2],
        (3.., 0) => &[0],
        _ => &[0, 1],
    }
}

/// A job goes dead when this many runs never reported back.
const MAX_LOST_RUNS: i32 = 5;

/// Time a worker has to report a result after the handler timeout.
const LEASE_MARGIN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct NewJob {
    pub kind: &'static str,
    pub payload: serde_json::Value,
    pub run_at: Option<Timestamp>,
    pub dedupe_key: Option<String>,
    pub max_attempts: u16,
}

impl Default for NewJob {
    fn default() -> Self {
        Self {
            kind: "",
            payload: serde_json::Value::Object(serde_json::Map::new()),
            run_at: None,
            dedupe_key: None,
            max_attempts: 8,
        }
    }
}

/// Insert a job in the caller's transaction. Returns `None` when an
/// unfinished job already holds the same non-null `dedupe_key`.
///
/// # Errors
/// Propagates database errors.
pub async fn enqueue(conn: &mut PgConnection, job: NewJob) -> anyhow::Result<Option<i64>> {
    let run_at = job.run_at.map(|t| t.as_offset());
    let id: Option<i64> = sqlx::query_scalar(
        "insert into platform.jobs (kind, payload, dedupe_key, run_at, max_attempts, lane)
         values ($1, $2, $3, coalesce($4, now()), $5, $6)
         on conflict (dedupe_key) where finished_at is null do nothing
         returning id",
    )
    .bind(job.kind)
    .bind(&job.payload)
    .bind(&job.dedupe_key)
    .bind(run_at)
    .bind(i32::from(job.max_attempts))
    .bind(lane_of(job.kind).stored())
    .fetch_optional(conn)
    .await?;
    Ok(id)
}

/// Ask for a merged job: "bring X up to date" (PL-01, ALGORITHMS-R1
/// section 2). One open row per (kind, key); the payload names only X, never
/// the change. A request that joins a waiting job moves it forward to the
/// earlier `run_at`, never back. A request that arrives while the job runs
/// sets `run_again`, so the job runs once more as a new run in the same row
/// and no change is lost. The update always locks the row, so a claim
/// (`skip locked`) cannot pass an uncommitted request.
///
/// # Errors
/// Propagates database errors.
pub async fn enqueue_merged(
    conn: &mut PgConnection,
    kind: &str,
    key: &str,
    payload: serde_json::Value,
    run_at: Timestamp,
) -> anyhow::Result<()> {
    // The length prefix keeps (kind, key) pairs apart whatever they contain.
    let dedupe_key = format!("merged:{}:{kind}{key}", kind.len());
    sqlx::query(
        "insert into platform.jobs (kind, payload, dedupe_key, run_at, lane)
         values ($1, $2, $3, $4, $5)
         on conflict (dedupe_key) where finished_at is null do update set
                payload = excluded.payload,
                run_at = least(platform.jobs.run_at, excluded.run_at),
                run_again = platform.jobs.run_again or platform.jobs.locked_by is not null",
    )
    .bind(kind)
    .bind(&payload)
    .bind(&dedupe_key)
    .bind(run_at.as_offset())
    .bind(lane_of(kind).stored())
    .execute(conn)
    .await?;
    Ok(())
}

pub enum JobError {
    Retry(anyhow::Error),
    Permanent(anyhow::Error),
}

/// The one conversion from a handler's error (OP-02): 429 and from 500 on
/// are tried again, everything else is permanent. The cause is kept whole:
/// `anyhow!("{e}")` would lose it.
impl From<AppError> for JobError {
    fn from(error: AppError) -> Self {
        let again = error.status == 429 || error.status >= 500;
        let cause = anyhow::Error::from(error);
        if again {
            Self::Retry(cause)
        } else {
            Self::Permanent(cause)
        }
    }
}

pub struct JobContext {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub job_id: i64,
    pub attempt: u16,
    /// Ports to outside systems. Release the database connection before a port call.
    pub ports: Arc<Ports>,
    /// The module registry, so a handler can send events (CN-03). Empty
    /// unless the worker was started with `run_worker_with_registry`.
    pub registry: Arc<Registry>,
}

pub type HandlerFn =
    fn(JobContext, serde_json::Value) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;

pub struct JobHandlerDef {
    pub kind: &'static str,
    pub handler: HandlerFn,
    pub timeout: Duration,
}

#[derive(Debug, Clone, Copy)]
pub struct WorkerOptions {
    pub concurrency: usize,
    pub poll_interval: Duration,
    pub lock_for: Duration,
}

impl Default for WorkerOptions {
    fn default() -> Self {
        Self {
            concurrency: 4,
            poll_interval: Duration::from_secs(1),
            lock_for: Duration::from_secs(300),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ScheduleDef {
    pub kind: &'static str,
    pub every: Option<Duration>,
    pub cron_utc: Option<&'static str>,
}

#[must_use]
pub fn builtin_schedules() -> Vec<ScheduleDef> {
    vec![ScheduleDef {
        kind: CLEANUP_JOB_KIND,
        every: Some(Duration::from_hours(24)),
        cron_utc: None,
    }]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueStats {
    pub pending: i64,
    pub running: i64,
    pub dead: i64,
}

/// # Errors
/// Propagates database errors.
pub async fn queue_stats(db: &Db) -> anyhow::Result<QueueStats> {
    let row: (i64, i64, i64) = sqlx::query_as(
        "select
           count(*) filter (where finished_at is null and dead_at is null
                             and (locked_until is null or locked_until <= now())),
           count(*) filter (where finished_at is null and dead_at is null
                             and locked_until > now()),
           count(*) filter (where dead_at is not null)
         from platform.jobs",
    )
    .fetch_one(&mut *db.acquire().await.map_err(anyhow::Error::from)?)
    .await?;
    Ok(QueueStats {
        pending: row.0,
        running: row.1,
        dead: row.2,
    })
}

/// `min(2^attempt * 5 s, 3600 s)`, saturating.
#[must_use]
pub fn backoff_cap(attempt: u16) -> Duration {
    let secs = 5u64
        .checked_shl(u32::from(attempt))
        .unwrap_or(u64::MAX)
        .min(3600);
    Duration::from_secs(secs)
}

/// Full jitter: uniform in `[0, backoff_cap(attempt)]`.
#[must_use]
pub fn backoff_delay(attempt: u16) -> Duration {
    let cap_ms = u64::try_from(backoff_cap(attempt).as_millis()).unwrap_or(u64::MAX);
    // RandomState is SipHash with OS-random keys: uniform enough for
    // jitter, no RNG dependency. The counter decorrelates rapid calls.
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(JITTER_COUNTER.fetch_add(1, Ordering::Relaxed));
    // Uniform draw in [0, cap]: top 53 hash bits scaled by the cap in
    // u128 integer arithmetic. Every step is observable in the
    // distribution, so mutation testing can verify it.
    let unit = u128::from(hasher.finish() >> 11);
    let delay_ms = unit * u128::from(cap_ms) / (1u128 << 53);
    Duration::from_millis(u64::try_from(delay_ms).unwrap_or(cap_ms))
}

fn truncate_error(message: &str) -> String {
    if message.len() <= 2048 {
        return message.to_owned();
    }
    let mut end = 2048;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    message[..end].to_owned()
}

struct Claimed {
    id: i64,
    kind: String,
    payload: serde_json::Value,
    /// Value after this claim: the fencing token, never reset (PL-01).
    attempts: i32,
    /// `attempts` when this run started; the attempt number is the difference.
    attempt_base: i32,
    max_attempts: i32,
    lost_runs: i32,
}

impl Claimed {
    /// The 1-based attempt number within this run.
    fn attempt(&self) -> i32 {
        self.attempts - self.attempt_base
    }

    /// The previous worker was lost and no run is left.
    fn is_exhausted(&self) -> bool {
        self.lost_runs >= MAX_LOST_RUNS || self.attempt() > self.max_attempts
    }
}

async fn claim(
    db: &Db,
    worker_id: &str,
    lease: Duration,
    lanes: &[i16],
) -> anyhow::Result<Option<Claimed>> {
    let row: Option<(i64, String, serde_json::Value, i32, i32, i32, i32)> = sqlx::query_as(
        "update platform.jobs set
                attempts = attempts + 1,
                lost_runs = lost_runs + case when locked_by is null then 0 else 1 end,
                locked_by = $1,
                locked_until = now() + make_interval(secs => $2)
         where id = (select id from platform.jobs
                     where finished_at is null and dead_at is null
                       and lane = any($3)
                       and run_at <= now()
                       and (locked_until is null or locked_until <= now())
                     order by lane, run_at, id
                     for update skip locked limit 1)
         returning id, kind, payload, attempts, attempt_base, max_attempts, lost_runs",
    )
    .bind(worker_id)
    .bind(lease.as_secs_f64())
    .bind(lanes)
    .fetch_optional(&mut *db.acquire().await.map_err(anyhow::Error::from)?)
    .await?;
    Ok(row.map(
        |(id, kind, payload, attempts, attempt_base, max_attempts, lost_runs)| Claimed {
            id,
            kind,
            payload,
            attempts,
            attempt_base,
            max_attempts,
            lost_runs,
        },
    ))
}

/// What storing a result did. `Dropped`: the lease was taken over, so the
/// result belonged to another worker and nobody logs it (OP-02).
enum Stored {
    Done,
    /// The job is dead now.
    Dead,
    Dropped,
    Failed,
}

async fn finish_ok(db: &Db, worker_id: &str, job: &Claimed) -> Stored {
    // A merged request during the run (run_again) makes the same row a new
    // run: attempt 1 again, but attempts itself never resets (fencing).
    let mut conn = match db.acquire().await {
        Ok(conn) => conn,
        Err(e) => {
            warn_not_stored(job.id, &e);
            return Stored::Failed;
        }
    };
    let update = sqlx::query(
        "update platform.jobs set
                finished_at = case when run_again then null else now() end,
                run_at = case when run_again then now() else run_at end,
                attempt_base = case when run_again then attempts else attempt_base end,
                lost_runs = case when run_again then 0 else lost_runs end,
                run_again = false,
                locked_by = null, locked_until = null
         where id = $1 and locked_by = $2 and attempts = $3 and finished_at is null",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .execute(&mut *conn)
    .await;
    stored(job.id, update.map(|done| done.rows_affected()))
}

async fn finish_fail(
    db: &Db,
    worker_id: &str,
    job: &Claimed,
    error: &str,
    permanent: bool,
) -> Stored {
    let dead = permanent || job.attempt() >= job.max_attempts;
    let delay_secs = backoff_delay(u16::try_from(job.attempt()).unwrap_or(u16::MAX)).as_secs_f64();
    let mut conn = match db.acquire().await {
        Ok(conn) => conn,
        Err(e) => {
            warn_not_stored(job.id, &e);
            return Stored::Failed;
        }
    };
    // run_again revives the row as a new run even when this run failed for
    // good; a retryable failure still waits out its back-off first. The
    // answer says whether the job is dead now, which decides the log level.
    let update: Result<Option<bool>, sqlx::Error> = sqlx::query_scalar(
        "update platform.jobs set last_error = $4,
                locked_by = null, locked_until = null,
                run_at = case when run_again and $5 then now()
                              when $5 then run_at
                              else now() + make_interval(secs => $6) end,
                dead_at = case when run_again then null
                               when $5 then now() else null end,
                finished_at = case when run_again then null
                                   when $5 then now() else null end,
                attempt_base = case when run_again then attempts else attempt_base end,
                lost_runs = case when run_again then 0 else lost_runs end,
                run_again = false
         where id = $1 and locked_by = $2 and attempts = $3 and finished_at is null
         returning dead_at is not null",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .bind(truncate_error(error))
    .bind(dead)
    .bind(delay_secs)
    .fetch_optional(&mut *conn)
    .await;
    match update {
        Ok(Some(true)) => Stored::Dead,
        Ok(Some(false)) => Stored::Done,
        Ok(None) => {
            // No `job failed` line: the result belonged to another worker.
            tracing::warn!(
                job_id = job.id,
                "job result dropped: another worker owns the job"
            );
            Stored::Dropped
        }
        Err(e) => {
            tracing::warn!(job_id = job.id, error = %format!("{e}"), "job result could not be stored");
            Stored::Failed
        }
    }
}

/// The WARN line for a job result that could not be stored because no
/// connection could be had (OP-02): the same line `stored` writes when
/// the update itself fails, with the whole reason (`{:#}`), so a lost
/// result is never silent during an outage.
fn warn_not_stored(job_id: i64, error: &AppError) {
    let reason = error
        .source
        .as_ref()
        .map_or_else(|| error.to_string(), |cause| format!("{cause:#}"));
    tracing::warn!(job_id, error = %reason, "job result could not be stored");
}

fn stored(job_id: i64, update: Result<u64, sqlx::Error>) -> Stored {
    match update {
        Ok(0) => {
            tracing::warn!(job_id, "job result dropped: another worker owns the job");
            Stored::Dropped
        }
        Ok(_) => Stored::Done,
        Err(e) => {
            tracing::warn!(job_id, error = %format!("{e}"), "job result could not be stored");
            Stored::Failed
        }
    }
}

fn cleanup_handler(
    ctx: JobContext,
    _payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let mut conn = ctx.db.acquire().await.map_err(JobError::from)?;
        sqlx::query(
            "delete from platform.jobs
             where finished_at is not null
               and finished_at < now() - interval '7 days'",
        )
        .execute(&mut *conn)
        .await
        .map_err(|e| JobError::Retry(e.into()))?;
        delete_old_effects(&ctx.db).await
    })
}

/// Events that no job can repeat any more, and answers after their 24 hours (PL-02).
async fn delete_old_effects(db: &Db) -> Result<(), JobError> {
    let mut conn = db.acquire().await?;
    for old in [
        "delete from platform.handled_events where handled_at < now() - interval '30 days'",
        "delete from platform.idempotency_keys where created_at < now() - interval '24 hours'",
    ] {
        sqlx::query(old)
            .execute(&mut *conn)
            .await
            .map_err(|e| JobError::Retry(e.into()))?;
    }
    Ok(())
}

type Handlers = HashMap<&'static str, (HandlerFn, Duration)>;

/// A handler is cancelled at its timeout, so a lease that outlasts the
/// longest timeout never expires under a healthy worker.
fn lease_length(lock_for: Duration, handlers: &Handlers) -> Duration {
    handlers
        .values()
        .map(|(_, timeout)| timeout.saturating_add(LEASE_MARGIN))
        .fold(lock_for, Duration::max)
}

fn panic_message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown cause")
}

/// Run one handler; a timeout or a panic becomes a retryable error.
async fn run_handler(
    handler: HandlerFn,
    timeout: Duration,
    ctx: JobContext,
    payload: serde_json::Value,
) -> Result<(), JobError> {
    // Everything inside the block, so a panic before the handler returns
    // its future, or while a timed-out future is dropped, is caught too.
    let run = async move { tokio::time::timeout(timeout, handler(ctx, payload)).await };
    match AssertUnwindSafe(run).catch_unwind().await {
        Ok(Ok(result)) => result,
        Ok(Err(_elapsed)) => Err(JobError::Retry(anyhow!(
            "handler timed out after {timeout:?} (timeout)"
        ))),
        Err(panic) => Err(JobError::Retry(anyhow!(
            "handler panicked: {}",
            panic_message(&*panic)
        ))),
    }
}

/// Run a claimed job and store its result.
async fn process(
    db: &Db,
    handlers: &Handlers,
    clock: &Arc<dyn Clock>,
    ports: &Arc<Ports>,
    registry: &Arc<Registry>,
    worker_id: &str,
    mut job: Claimed,
) {
    let result = if job.is_exhausted() {
        Err(JobError::Permanent(anyhow!(
            "worker lost: {} runs never reported back, and no attempt is left (attempt {} of {})",
            job.lost_runs,
            job.attempt(),
            job.max_attempts
        )))
    } else if let Some(&(handler, timeout)) = handlers.get(job.kind.as_str()) {
        let ctx = JobContext {
            db: db.clone(),
            clock: Arc::clone(clock),
            job_id: job.id,
            attempt: u16::try_from(job.attempt()).unwrap_or(u16::MAX),
            ports: Arc::clone(ports),
            registry: Arc::clone(registry),
        };
        run_handler(handler, timeout, ctx, job.payload.take()).await
    } else {
        Err(JobError::Permanent(anyhow!(
            "no handler registered for kind {}",
            job.kind
        )))
    };
    match result {
        Ok(()) => {
            finish_ok(db, worker_id, &job).await;
        }
        Err(error) => {
            let (cause, permanent) = match error {
                JobError::Retry(e) => (e, false),
                JobError::Permanent(e) => (e, true),
            };
            // One line for each failed run, after the result is stored, with
            // the whole cause that `last_error` holds (OP-02): WARN when it
            // is tried again or lives on, ERROR when the job is dead.
            let text = truncate_error(&format!("{cause:#}"));
            match finish_fail(db, worker_id, &job, &text, permanent).await {
                Stored::Dead => tracing::error!(
                    job_id = job.id,
                    kind = %job.kind,
                    attempt = job.attempt(),
                    error = %text,
                    "job failed"
                ),
                Stored::Done => tracing::warn!(
                    job_id = job.id,
                    kind = %job.kind,
                    attempt = job.attempt(),
                    error = %text,
                    "job failed"
                ),
                Stored::Dropped | Stored::Failed => {}
            }
        }
    }
}

/// [`run_worker_with_ports`] with the default ports, which do nothing.
pub async fn run_worker(
    db: Db,
    registry: Vec<JobHandlerDef>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    run_worker_with_ports(db, Arc::new(Ports::default()), registry, opts, shutdown).await;
}

/// Run the worker loop until `shutdown` is cancelled; in-flight jobs
/// are awaited (up to their handler timeout), no new ones claimed.
/// Every handler gets `ports` in its [`JobContext`].
pub async fn run_worker_with_ports(
    db: Db,
    ports: Arc<Ports>,
    registry: Vec<JobHandlerDef>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    let empty = Arc::new(Registry::build(&[]).expect("an empty registry"));
    run_worker_inner(db, ports, registry, empty, opts, shutdown).await;
}

/// Like [`run_worker_with_ports`], but the handlers come from the module
/// registry and every job gets it in its [`JobContext`], so a handler can
/// send events (CN-03). `vocuc worker` uses this one.
pub async fn run_worker_with_registry(
    db: Db,
    ports: Arc<Ports>,
    registry: Arc<Registry>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    let handlers = registry.job_handlers();
    run_worker_inner(db, ports, handlers, registry, opts, shutdown).await;
}

async fn run_worker_inner(
    db: Db,
    ports: Arc<Ports>,
    registry: Vec<JobHandlerDef>,
    module_registry: Arc<Registry>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    let mut handlers: Handlers = registry
        .into_iter()
        .map(|d| (d.kind, (d.handler, d.timeout)))
        .collect();
    handlers
        .entry(CLEANUP_JOB_KIND)
        .or_insert((cleanup_handler, Duration::from_secs(60)));
    let lease = lease_length(opts.lock_for, &handlers);
    let handlers = Arc::new(handlers);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let concurrency = opts.concurrency.max(1);
    // One line for an outage of the whole worker, not one per slot (OP-02).
    let claim_down = Arc::new(AtomicBool::new(false));
    let mut tasks = tokio::task::JoinSet::new();
    for slot in 0..concurrency {
        let db = db.clone();
        let handlers = Arc::clone(&handlers);
        let clock = Arc::clone(&clock);
        let ports = Arc::clone(&ports);
        let module_registry = Arc::clone(&module_registry);
        let claim_down = Arc::clone(&claim_down);
        let shutdown = shutdown.clone();
        tasks.spawn(async move {
            let worker_id = format!("worker-{}-{slot}", std::process::id());
            loop {
                if shutdown.is_cancelled() {
                    break;
                }
                match claim(&db, &worker_id, lease, slot_lanes(concurrency, slot)).await {
                    Ok(claimed) => {
                        if claim_down.swap(false, Ordering::SeqCst) {
                            tracing::info!("job claim works again");
                        }
                        match claimed {
                            Some(job) => {
                                process(
                                    &db,
                                    &handlers,
                                    &clock,
                                    &ports,
                                    &module_registry,
                                    &worker_id,
                                    job,
                                )
                                .await;
                            }
                            None => {
                                tokio::select! {
                                    () = shutdown.cancelled() => break,
                                    () = tokio::time::sleep(opts.poll_interval) => {}
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if !claim_down.swap(true, Ordering::SeqCst) {
                            tracing::warn!(error = %format!("{e:#}"), "job claim failed");
                        }
                        tokio::select! {
                            () = shutdown.cancelled() => break,
                            () = tokio::time::sleep(opts.poll_interval) => {}
                        }
                    }
                }
            }
        });
    }
    while tasks.join_next().await.is_some() {}
}

fn cron_field_matches(field: &str, value: u32) -> bool {
    field.split(',').any(|part| {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().unwrap_or(1).max(1)),
            None => (part, 1),
        };
        let (lo, hi) = if range == "*" {
            (0, u32::MAX)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().unwrap_or(u32::MAX), b.parse().unwrap_or(u32::MAX))
        } else {
            let v = range.parse().unwrap_or(u32::MAX);
            (v, v)
        };
        value >= lo && value <= hi && (value - lo).is_multiple_of(step)
    })
}

/// 5-field UTC cron: minute hour day-of-month month day-of-week.
fn cron_matches(expr: &str, unix_secs: i64) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    let Ok(dt) = time::OffsetDateTime::from_unix_timestamp(unix_secs) else {
        return false;
    };
    cron_field_matches(fields[0], dt.minute().into())
        && cron_field_matches(fields[1], dt.hour().into())
        && cron_field_matches(fields[2], dt.day().into())
        && cron_field_matches(fields[3], u32::from(dt.month() as u8))
        && cron_field_matches(fields[4], u32::from(dt.weekday().number_from_sunday() - 1))
}

/// The slot of `schedule` that is due at `unix`: the identity of the
/// schedule and the slot number.
fn due_slot(schedule: &ScheduleDef, unix: i64) -> Option<(String, i64)> {
    let kind = schedule.kind;
    if let Some(every) = schedule.every {
        let period = i64::try_from(every.as_secs()).unwrap_or(i64::MAX).max(1);
        Some((format!("{kind}:every:{period}"), unix.div_euclid(period)))
    } else if let Some(cron) = schedule.cron_utc {
        cron_matches(cron, unix).then(|| (format!("{kind}:cron:{cron}"), unix.div_euclid(60)))
    } else {
        None
    }
}

/// Take the slot and enqueue its job in one transaction; nothing happens
/// when this slot or a newer one was taken before.
async fn enqueue_slot(
    db: &Db,
    kind: &'static str,
    schedule: String,
    slot: i64,
    now: Timestamp,
) -> Result<(), AppError> {
    with_tx(db, |conn| {
        Box::pin(async move {
            let taken = sqlx::query(
                "insert into platform.schedule_slots (schedule, last_slot) values ($1, $2)
                 on conflict (schedule) do update
                 set last_slot = excluded.last_slot, updated_at = now()
                 where schedule_slots.last_slot < excluded.last_slot",
            )
            .bind(&schedule)
            .bind(slot)
            .execute(&mut *conn)
            .await
            .map_err(|e| AppError::internal(e.into()))?;
            if taken.rows_affected() == 1 {
                let job = NewJob {
                    kind,
                    run_at: Some(now),
                    dedupe_key: Some(format!("{schedule}:{slot}")),
                    ..NewJob::default()
                };
                enqueue(conn, job).await.map_err(AppError::internal)?;
            }
            Ok(())
        })
    })
    .await
}

/// Enqueue periodic jobs once per slot; safe with several instances and
/// across restarts (`platform.schedule_slots`). Polls every 200 ms; a
/// pass without a new slot does not touch the database.
pub async fn run_scheduler(
    db: Db,
    schedules: Vec<ScheduleDef>,
    clock: Arc<dyn Clock>,
    shutdown: CancellationToken,
) {
    // Last slot per schedule whose transaction committed, by this process
    // or before it. Only a shortcut: the table decides between processes.
    let mut stored: HashMap<String, i64> = HashMap::new();
    // One line per schedule for an outage, not one per try (OP-02).
    let mut down: std::collections::HashSet<&'static str> = std::collections::HashSet::new();
    loop {
        let now = clock.now();
        let unix = now.as_offset().unix_timestamp();
        for schedule in &schedules {
            let Some((name, slot)) = due_slot(schedule, unix) else {
                continue;
            };
            if stored.get(&name).is_some_and(|last| slot <= *last) {
                continue;
            }
            match enqueue_slot(&db, schedule.kind, name.clone(), slot, now).await {
                Ok(()) => {
                    stored.insert(name, slot);
                    if down.remove(schedule.kind) {
                        tracing::info!(kind = schedule.kind, "scheduler: enqueue works again");
                    }
                }
                Err(e) => {
                    // `{:#}`, never `{:?}`: the Debug form can print row values.
                    if down.insert(schedule.kind) {
                        tracing::warn!(
                            error = %format!("{:#}", anyhow::Error::from(e)),
                            kind = schedule.kind,
                            "scheduler: enqueue failed"
                        );
                    }
                }
            }
        }
        tokio::select! {
            () = shutdown.cancelled() => break,
            () = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_basics() {
        // 2026-12-20 is a Sunday.
        let dt = time::macros::datetime!(2026-12-20 12:34:00 UTC);
        let unix = dt.unix_timestamp();
        assert!(cron_matches("34 12 * * *", unix));
        assert!(cron_matches("*/2 12 * * 0", unix)); // Sunday = 0
        assert!(!cron_matches("35 12 * * *", unix));
        assert!(!cron_matches("34 13 * * *", unix));
        assert!(cron_matches("34 12 20 12 *", unix));
        assert!(!cron_matches("34 12 21 12 *", unix));
        assert!(!cron_matches("34 12 20 11 *", unix));
        assert!(cron_matches("30-40 12 * * *", unix));
        assert!(!cron_matches("40-50 12 * * *", unix));
        assert!(cron_matches("0,34,59 12 * * *", unix));
        assert!(!cron_matches("0,59 12 * * *", unix));
        assert!(cron_field_matches("1-10/3", 4));
        assert!(!cron_field_matches("1-10/3", 5));
        assert!(!cron_matches("* * * *", unix));
        assert!(!cron_matches("34 12 * * * *", unix));
    }

    #[test]
    fn truncate_error_bounds() {
        assert_eq!(truncate_error("short"), "short");
        let long = "x".repeat(3000);
        assert_eq!(truncate_error(&long).len(), 2048);
        let unicode = "ế".repeat(1000); // 3 bytes each
        let cut = truncate_error(&unicode);
        assert!(cut.len() <= 2048 && cut.is_char_boundary(cut.len()));
    }

    #[test]
    fn panic_message_reads_both_string_types() {
        assert_eq!(panic_message(&"literal"), "literal");
        assert_eq!(panic_message(&String::from("formatted")), "formatted");
        assert_eq!(panic_message(&7_u8), "unknown cause");
    }

    #[test]
    fn slot_names_and_numbers() {
        let def = |every, cron_utc| ScheduleDef {
            kind: "k",
            every,
            cron_utc,
        };
        let every = |ms| Some(Duration::from_millis(ms));
        let slot = |name: &str, n| Some((name.to_owned(), n));
        assert_eq!(
            due_slot(&def(every(60_000), None), 119),
            slot("k:every:60", 1)
        );
        assert_eq!(
            due_slot(&def(every(60_000), None), 120),
            slot("k:every:60", 2)
        );
        // Shorter than a second: one slot per second.
        assert_eq!(due_slot(&def(every(200), None), 7), slot("k:every:1", 7));
        let hourly = def(None, Some("0 * * * *"));
        assert_eq!(due_slot(&hourly, 3_659), slot("k:cron:0 * * * *", 60));
        assert_eq!(due_slot(&hourly, 3_660), None);
        assert_eq!(due_slot(&def(None, None), 0), None);
    }

    #[test]
    fn backoff_cap_values() {
        assert_eq!(backoff_cap(0), Duration::from_secs(5));
        assert_eq!(backoff_cap(1), Duration::from_secs(10));
        assert_eq!(backoff_cap(9), Duration::from_secs(2560));
        assert_eq!(backoff_cap(10), Duration::from_secs(3600));
        assert_eq!(backoff_cap(u16::MAX), Duration::from_secs(3600));
    }

    #[test]
    fn lanes_of_kinds() {
        assert_eq!(lane_of("catalog.revalidate_pages"), Lane::Urgent);
        assert_eq!(lane_of("media.process"), Lane::Heavy);
        assert_eq!(lane_of("jobs.cleanup"), Lane::Normal);
        assert_eq!(lane_of("anything.else"), Lane::Normal);
        assert_eq!(Lane::Urgent.stored(), 0);
        assert_eq!(Lane::Normal.stored(), 1);
        assert_eq!(Lane::Heavy.stored(), 2);
        assert!(LANES.contains(&("catalog.revalidate_pages", Lane::Urgent)));
        assert!(LANES.contains(&("media.process", Lane::Heavy)));
    }

    #[test]
    fn slot_lane_table() {
        // One slot takes every lane; with two, only the first takes heavy.
        assert_eq!(slot_lanes(1, 0), &[0, 1, 2]);
        assert_eq!(slot_lanes(2, 0), &[0, 1, 2]);
        assert_eq!(slot_lanes(2, 1), &[0, 1]);
        // Three or more: slot 0 urgent only, slot 1 every lane, rest no heavy.
        for concurrency in [3, 4, 8] {
            assert_eq!(slot_lanes(concurrency, 0), &[0]);
            assert_eq!(slot_lanes(concurrency, 1), &[0, 1, 2]);
            for slot in 2..concurrency {
                assert_eq!(slot_lanes(concurrency, slot), &[0, 1]);
            }
        }
    }

    #[test]
    fn attempt_number_is_relative_to_the_run() {
        let job = |attempts, attempt_base, max_attempts, lost_runs| Claimed {
            id: 1,
            kind: "k".to_owned(),
            payload: serde_json::Value::Null,
            attempts,
            attempt_base,
            max_attempts,
            lost_runs,
        };
        assert_eq!(job(1, 0, 8, 0).attempt(), 1);
        assert_eq!(job(13, 12, 8, 0).attempt(), 1);
        assert!(!job(8, 0, 8, 0).is_exhausted());
        assert!(job(9, 0, 8, 0).is_exhausted());
        assert!(!job(20, 12, 8, 0).is_exhausted());
        assert!(job(21, 12, 8, 0).is_exhausted());
        assert!(job(1, 0, 8, MAX_LOST_RUNS).is_exhausted());
        assert!(!job(1, 0, 8, MAX_LOST_RUNS - 1).is_exhausted());
    }

    #[test]
    fn defaults() {
        assert_eq!(NewJob::default().max_attempts, 8);
        let opts = WorkerOptions::default();
        assert_eq!(opts.concurrency, 4);
        assert_eq!(opts.poll_interval, Duration::from_secs(1));
        assert_eq!(opts.lock_for, Duration::from_secs(300));
        assert!(
            builtin_schedules()
                .iter()
                .any(|s| s.kind == CLEANUP_JOB_KIND)
        );
    }

    #[test]
    fn not_stored_without_a_connection_warns_with_the_reason() {
        use std::io;
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Lines(Arc<Mutex<Vec<u8>>>);
        impl io::Write for Lines {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
            type Writer = Self;
            fn make_writer(&'a self) -> Self {
                self.clone()
            }
        }

        let lines = Lines::default();
        let subscriber = crate::telemetry::json_subscriber("info", lines.clone());
        let error = AppError::internal(
            anyhow::anyhow!("connection refused").context("the database did not answer"),
        );
        tracing::subscriber::with_default(subscriber, || warn_not_stored(42, &error));
        let text = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(line["level"], "WARN");
        assert_eq!(line["message"], "job result could not be stored");
        assert_eq!(line["job_id"], 42);
        assert_eq!(
            line["error"],
            "the database did not answer: connection refused"
        );
    }
}
