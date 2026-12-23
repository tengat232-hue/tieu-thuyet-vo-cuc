//! Durable job queue in PostgreSQL (M0-05, ADR-009): enqueue in the
//! caller's transaction, claim with `FOR UPDATE SKIP LOCKED`, retry
//! with full-jitter back-off, dead-letter after `max_attempts`.
//! A scheduler enqueues periodic jobs once per time slot (dedupe key),
//! even with several scheduler instances.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static JITTER_COUNTER: AtomicU64 = AtomicU64::new(0);
use std::time::Duration;

use futures::FutureExt;
use kernel::{Clock, SystemClock, Timestamp};
use sqlx::PgConnection;
use tokio_util::sync::CancellationToken;

use crate::db::Db;

/// A job whose worker vanished this many times is dead: it probably kills its worker.
const MAX_LOST_RUNS: i32 = 5;
/// Time to report a result after the longest handler timeout.
const LEASE_MARGIN: Duration = Duration::from_secs(30);

pub const CLEANUP_JOB_KIND: &str = "jobs.cleanup";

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
        "insert into platform.jobs (kind, payload, dedupe_key, run_at, max_attempts)
         values ($1, $2, $3, coalesce($4, now()), $5)
         on conflict (dedupe_key) where finished_at is null do nothing
         returning id",
    )
    .bind(job.kind)
    .bind(&job.payload)
    .bind(&job.dedupe_key)
    .bind(run_at)
    .bind(i32::from(job.max_attempts))
    .fetch_optional(conn)
    .await?;
    Ok(id)
}

pub enum JobError {
    Retry(anyhow::Error),
    Permanent(anyhow::Error),
}

pub struct JobContext {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub job_id: i64,
    pub attempt: u16,
    pub ports: Arc<crate::state::Ports>,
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
    .fetch_one(db.pool())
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
    attempts: i32,
    max_attempts: i32,
    lost_runs: i32,
}

async fn claim(db: &Db, worker_id: &str, lock_for: Duration) -> anyhow::Result<Option<Claimed>> {
    let lock_secs = lock_for.as_secs_f64();
    let row: Option<(i64, String, serde_json::Value, i32, i32, i32)> = sqlx::query_as(
        "update platform.jobs set locked_by = $1,
                attempts = attempts + 1,
                lost_runs = lost_runs + (locked_by is not null)::int,
                locked_until = now() + make_interval(secs => $2)
         where id = (select id from platform.jobs
                     where finished_at is null and dead_at is null
                       and run_at <= now()
                       and (locked_until is null or locked_until <= now())
                     order by run_at, id
                     for update skip locked limit 1)
         returning id, kind, payload, attempts, max_attempts, lost_runs",
    )
    .bind(worker_id)
    .bind(lock_secs)
    .fetch_optional(db.pool())
    .await?;
    Ok(row.map(
        |(id, kind, payload, attempts, max_attempts, lost_runs)| Claimed {
            id,
            kind,
            payload,
            attempts,
            max_attempts,
            lost_runs,
        },
    ))
}

/// Reports only when this run still owns the job: `attempts` is the fencing token.
fn log_report(job: &Claimed, result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>) {
    match result {
        Ok(done) if done.rows_affected() == 0 => {
            tracing::warn!(job_id = job.id, "job was taken over; result dropped");
        }
        Ok(_) => {}
        Err(e) => tracing::warn!(job_id = job.id, error = %e, "job result not stored"),
    }
}

async fn finish_ok(db: &Db, worker_id: &str, job: &Claimed) {
    let result = sqlx::query(
        "update platform.jobs set finished_at = now(), locked_by = null, locked_until = null
         where id = $1 and locked_by = $2 and attempts = $3 and finished_at is null",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .execute(db.pool())
    .await;
    log_report(job, result);
}

async fn finish_fail(db: &Db, worker_id: &str, job: &Claimed, error: &str, permanent: bool) {
    let dead = permanent || job.attempts >= job.max_attempts;
    let delay_secs = backoff_delay(u16::try_from(job.attempts).unwrap_or(u16::MAX)).as_secs_f64();
    let result = sqlx::query(
        "update platform.jobs set last_error = $4,
                locked_by = null, locked_until = null,
                run_at = case when $5 then run_at
                              else now() + make_interval(secs => $6) end,
                dead_at = case when $5 then now() else null end,
                finished_at = case when $5 then now() else null end
         where id = $1 and locked_by = $2 and attempts = $3 and finished_at is null",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .bind(truncate_error(error))
    .bind(dead)
    .bind(delay_secs)
    .execute(db.pool())
    .await;
    log_report(job, result);
}

/// Runs the handler; `Err((message, permanent))` when it fails, times out or panics.
async fn run_job(
    db: &Db,
    clock: &Arc<dyn Clock>,
    ports: &Arc<crate::state::Ports>,
    handlers: &HashMap<&'static str, (HandlerFn, Duration)>,
    job: &Claimed,
) -> Result<(), (String, bool)> {
    if job.lost_runs >= MAX_LOST_RUNS || job.attempts > job.max_attempts {
        let lost = format!("worker lost {} times while running this job", job.lost_runs);
        return Err((lost, true));
    }
    let Some(&(handler, timeout)) = handlers.get(job.kind.as_str()) else {
        let missing = format!("no handler registered for kind {}", job.kind);
        return Err((missing, true));
    };
    let ctx = JobContext {
        db: db.clone(),
        clock: Arc::clone(clock),
        job_id: job.id,
        attempt: u16::try_from(job.attempts).unwrap_or(u16::MAX),
        ports: Arc::clone(ports),
    };
    let payload = job.payload.clone();
    // The call itself is inside the future: a handler may panic before it returns one.
    let run = AssertUnwindSafe(async move { handler(ctx, payload).await }).catch_unwind();
    match tokio::time::timeout(timeout, run).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(JobError::Retry(e)))) => Err((format!("{e:#}"), false)),
        Ok(Ok(Err(JobError::Permanent(e)))) => Err((format!("{e:#}"), true)),
        Ok(Err(_)) => Err(("handler panicked (panic)".to_owned(), false)),
        Err(_) => {
            let late = format!("handler timed out after {timeout:?} (timeout)");
            Err((late, false))
        }
    }
}

fn cleanup_handler(
    ctx: JobContext,
    _payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        sqlx::query(
            "delete from platform.jobs
             where finished_at is not null
               and finished_at < now() - interval '7 days'",
        )
        .execute(ctx.db.pool())
        .await
        .map_err(|e| JobError::Retry(e.into()))?;
        Ok(())
    })
}

/// Run the worker loop until `shutdown` is cancelled; in-flight jobs
/// are awaited (up to their handler timeout), no new ones claimed.
pub async fn run_worker(
    db: Db,
    registry: Vec<JobHandlerDef>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    run_worker_with_ports(
        db,
        Arc::new(crate::state::Ports::default()),
        registry,
        opts,
        shutdown,
    )
    .await;
}

pub async fn run_worker_with_ports(
    db: Db,
    ports: Arc<crate::state::Ports>,
    registry: Vec<JobHandlerDef>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    let mut handlers: HashMap<&'static str, (HandlerFn, Duration)> = registry
        .into_iter()
        .map(|d| (d.kind, (d.handler, d.timeout)))
        .collect();
    handlers
        .entry(CLEANUP_JOB_KIND)
        .or_insert((cleanup_handler, Duration::from_secs(60)));
    // A handler stops at its timeout, so a healthy worker never outlives this lease.
    let longest = handlers.values().map(|&(_, timeout)| timeout).max();
    let lease = opts
        .lock_for
        .max(longest.unwrap_or_default() + LEASE_MARGIN);
    let handlers = Arc::new(handlers);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let concurrency = opts.concurrency.max(1);
    let mut tasks = tokio::task::JoinSet::new();
    for slot in 0..concurrency {
        let db = db.clone();
        let handlers = Arc::clone(&handlers);
        let clock = Arc::clone(&clock);
        let ports = Arc::clone(&ports);
        let shutdown = shutdown.clone();
        tasks.spawn(async move {
            let worker_id = format!("worker-{}-{slot}", std::process::id());
            loop {
                if shutdown.is_cancelled() {
                    break;
                }
                match claim(&db, &worker_id, lease).await {
                    Ok(Some(job)) => match run_job(&db, &clock, &ports, &handlers, &job).await {
                        Ok(()) => finish_ok(&db, &worker_id, &job).await,
                        Err((error, permanent)) => {
                            finish_fail(&db, &worker_id, &job, &error, permanent).await;
                        }
                    },
                    Ok(None) => {
                        tokio::select! {
                            () = shutdown.cancelled() => break,
                            () = tokio::time::sleep(opts.poll_interval) => {}
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "job claim failed");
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

/// The schedule's name and its current slot, or `None` when a cron schedule is not due.
fn current_slot(schedule: &ScheduleDef, unix: i64) -> Option<(String, i64)> {
    if let Some(every) = schedule.every {
        let secs = every.as_secs().max(1);
        let period = i64::try_from(secs).unwrap_or(i64::MAX);
        let name = format!("{}:every:{secs}", schedule.kind);
        return Some((name, unix.div_euclid(period)));
    }
    let cron = schedule.cron_utc.filter(|cron| cron_matches(cron, unix))?;
    let name = format!("{}:cron:{cron}", schedule.kind);
    Some((name, unix.div_euclid(60)))
}

/// Takes the slot and enqueues its job in one transaction; does nothing for a slot already taken.
async fn enqueue_slot(
    db: &Db,
    kind: &'static str,
    name: &str,
    slot: i64,
    now: Timestamp,
) -> anyhow::Result<()> {
    let mut tx = db.pool().begin().await?;
    let taken = sqlx::query(
        "insert into platform.schedule_slots (schedule, last_slot) values ($1, $2)
         on conflict (schedule) do update set last_slot = excluded.last_slot, updated_at = now()
         where schedule_slots.last_slot < excluded.last_slot",
    )
    .bind(name)
    .bind(slot)
    .execute(&mut *tx)
    .await?;
    if taken.rows_affected() == 1 {
        let job = NewJob {
            kind,
            run_at: Some(now),
            dedupe_key: Some(format!("{name}:{slot}")),
            ..NewJob::default()
        };
        enqueue(&mut tx, job).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Enqueue periodic jobs once per slot; safe with several instances and restarts
/// (`platform.schedule_slots`). Polls at most every second.
pub async fn run_scheduler(
    db: Db,
    schedules: Vec<ScheduleDef>,
    clock: Arc<dyn Clock>,
    shutdown: CancellationToken,
) {
    loop {
        let now = clock.now();
        let unix = now.as_offset().unix_timestamp();
        for schedule in &schedules {
            if let Some((name, slot)) = current_slot(schedule, unix)
                && let Err(e) = enqueue_slot(&db, schedule.kind, &name, slot, now).await
            {
                tracing::warn!(error = %e, schedule = %name, "scheduler: enqueue failed");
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
    fn backoff_cap_values() {
        assert_eq!(backoff_cap(0), Duration::from_secs(5));
        assert_eq!(backoff_cap(1), Duration::from_secs(10));
        assert_eq!(backoff_cap(9), Duration::from_secs(2560));
        assert_eq!(backoff_cap(10), Duration::from_secs(3600));
        assert_eq!(backoff_cap(u16::MAX), Duration::from_secs(3600));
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
}
