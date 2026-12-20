//! Minimal reference implementation of `platform::jobs` for verifying M0-05 pack (DO NOT MERGE).

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Result;
use kernel::{Clock, SystemClock, Timestamp};
use serde_json::Value;
use sqlx::PgConnection;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::Db;

pub const CLEANUP_JOB_KIND: &str = "jobs.cleanup";
const MAX_ERROR_BYTES: usize = 2048;
const MAX_BACKOFF_SECS: u64 = 3600;
const BASE_BACKOFF_SECS: u64 = 5;

pub struct NewJob {
    pub kind: &'static str,
    pub payload: Value,
    pub run_at: Option<Timestamp>,
    pub dedupe_key: Option<String>,
    pub max_attempts: u16,
}

impl Default for NewJob {
    fn default() -> Self {
        Self {
            kind: "",
            payload: Value::Null,
            run_at: None,
            dedupe_key: None,
            max_attempts: 8,
        }
    }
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
}

pub type HandlerFn =
    fn(JobContext, Value) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'static>>;

#[derive(Clone, Copy)]
pub struct JobHandlerDef {
    pub kind: &'static str,
    pub handler: HandlerFn,
    pub timeout: Duration,
}

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug)]
pub struct ScheduleDef {
    pub kind: &'static str,
    pub every: Option<Duration>,
    pub cron_utc: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueStats {
    pub pending: i64,
    pub running: i64,
    pub dead: i64,
}

pub fn builtin_schedules() -> Vec<ScheduleDef> {
    vec![ScheduleDef {
        kind: CLEANUP_JOB_KIND,
        every: None,
        cron_utc: Some("0 20 * * *"),
    }]
}

pub fn backoff_cap(attempt: u16) -> Duration {
    let pow = 2_u64.saturating_pow(u32::from(attempt));
    let secs = pow.saturating_mul(BASE_BACKOFF_SECS).min(MAX_BACKOFF_SECS);
    Duration::from_secs(secs)
}

fn next_unit_f64() -> f64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let mut s = STATE.load(Ordering::Relaxed);
    if s == 0 {
        let seed = RandomState::new().build_hasher().finish() | 1;
        STATE.store(seed, Ordering::Relaxed);
        s = seed;
    }
    let next = s
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    STATE.store(next, Ordering::Relaxed);
    let hi = u32::try_from(next >> 32).unwrap_or(0);
    f64::from(hi) / (f64::from(u32::MAX) + 1.0)
}

pub fn backoff_delay(attempt: u16) -> Duration {
    let cap = backoff_cap(attempt);
    let frac = next_unit_f64();
    Duration::from_secs_f64(cap.as_secs_f64() * frac)
}

fn truncate_utf8(msg: &str, max_bytes: usize) -> &str {
    if msg.len() <= max_bytes {
        return msg;
    }
    let mut end = max_bytes;
    while !msg.is_char_boundary(end) {
        end -= 1;
    }
    &msg[..end]
}

pub async fn enqueue(conn: &mut PgConnection, job: NewJob) -> Result<Option<i64>> {
    let max_attempts = i16::try_from(job.max_attempts)?;
    let run_at = job.run_at.map(|t| t.as_offset());
    let id: Option<i64> = sqlx::query_scalar(
        "insert into platform.jobs (kind, payload, dedupe_key, run_at, max_attempts)
         values ($1, $2, $3, coalesce($4, now()), $5)
         on conflict (dedupe_key) where finished_at is null do nothing
         returning id",
    )
    .bind(job.kind)
    .bind(job.payload)
    .bind(job.dedupe_key)
    .bind(run_at)
    .bind(max_attempts)
    .fetch_optional(conn)
    .await?;
    Ok(id)
}

pub async fn queue_stats(db: &Db) -> Result<QueueStats> {
    let (pending, running, dead): (i64, i64, i64) = sqlx::query_as(
        "select
            count(*) filter (where finished_at is null and dead_at is null and (locked_until is null or locked_until <= now())) as pending,
            count(*) filter (where finished_at is null and dead_at is null and locked_until is not null and locked_until > now()) as running,
            count(*) filter (where dead_at is not null) as dead
         from platform.jobs",
    )
    .fetch_one(db.pool())
    .await?;
    Ok(QueueStats {
        pending,
        running,
        dead,
    })
}

fn cleanup_handler(
    ctx: JobContext,
    _payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'static>> {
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

#[derive(sqlx::FromRow)]
struct ClaimedJob {
    id: i64,
    kind: String,
    payload: Value,
    attempts: i16,
    max_attempts: i16,
}

async fn claim_one(db: &Db, worker_id: &str, lock_for: Duration) -> Result<Option<ClaimedJob>> {
    let lock_secs = lock_for.as_secs_f64();
    let row = sqlx::query_as(
        "with next as (
             select id
             from platform.jobs
             where finished_at is null
               and dead_at is null
               and run_at <= now()
               and (locked_until is null or locked_until <= now())
             order by run_at asc, id asc
             for update skip locked
             limit 1
         )
         update platform.jobs j
         set locked_by = $1,
             locked_until = now() + make_interval(secs => $2),
             attempts = j.attempts + 1
         from next
         where j.id = next.id
         returning j.id, j.kind, j.payload, j.attempts, j.max_attempts",
    )
    .bind(worker_id)
    .bind(lock_secs)
    .fetch_optional(db.pool())
    .await?;
    Ok(row)
}

async fn mark_done(db: &Db, id: i64) {
    let _ = sqlx::query(
        "update platform.jobs
         set finished_at = now(), locked_by = null, locked_until = null
         where id = $1",
    )
    .bind(id)
    .execute(db.pool())
    .await;
}

async fn mark_dead(db: &Db, id: i64, err: &str) {
    let truncated = truncate_utf8(err, MAX_ERROR_BYTES);
    let _ = sqlx::query(
        "update platform.jobs
         set finished_at = now(), dead_at = now(), last_error = $2,
             locked_by = null, locked_until = null
         where id = $1",
    )
    .bind(id)
    .bind(truncated)
    .execute(db.pool())
    .await;
}

async fn mark_retry(db: &Db, id: i64, attempt: u16, err: &str) {
    let delay = backoff_delay(attempt).as_secs_f64();
    let truncated = truncate_utf8(err, MAX_ERROR_BYTES);
    let _ = sqlx::query(
        "update platform.jobs
         set run_at = now() + make_interval(secs => $2),
             last_error = $3,
             locked_by = null,
             locked_until = null
         where id = $1",
    )
    .bind(id)
    .bind(delay)
    .bind(truncated)
    .execute(db.pool())
    .await;
}

async fn execute_job(db: Db, def: Option<JobHandlerDef>, job: ClaimedJob) {
    let attempt = u16::try_from(job.attempts.max(1)).unwrap_or(u16::MAX);
    let max_attempts = u16::try_from(job.max_attempts.max(1)).unwrap_or(u16::MAX);
    let Some(handler_def) = def else {
        mark_dead(&db, job.id, &format!("unknown job kind: {}", job.kind)).await;
        return;
    };
    let ctx = JobContext {
        db: db.clone(),
        clock: Arc::new(SystemClock),
        job_id: job.id,
        attempt,
    };
    let outcome = tokio::time::timeout(handler_def.timeout, (handler_def.handler)(ctx, job.payload)).await;
    match outcome {
        Ok(Ok(())) => mark_done(&db, job.id).await,
        Ok(Err(JobError::Permanent(e))) => mark_dead(&db, job.id, &format!("{e:#}")).await,
        Ok(Err(JobError::Retry(e))) => {
            if attempt >= max_attempts {
                mark_dead(&db, job.id, &format!("{e:#}")).await;
            } else {
                mark_retry(&db, job.id, attempt, &format!("{e:#}")).await;
            }
        }
        Err(_) => {
            let msg = format!("job timed out after {:?}", handler_def.timeout);
            if attempt >= max_attempts {
                mark_dead(&db, job.id, &msg).await;
            } else {
                mark_retry(&db, job.id, attempt, &msg).await;
            }
        }
    }
}

pub async fn run_worker(
    db: Db,
    registry: Vec<JobHandlerDef>,
    opts: WorkerOptions,
    shutdown: CancellationToken,
) {
    let mut handlers: HashMap<&'static str, JobHandlerDef> = registry
        .into_iter()
        .map(|d| (d.kind, d))
        .collect();
    handlers
        .entry(CLEANUP_JOB_KIND)
        .or_insert(JobHandlerDef {
            kind: CLEANUP_JOB_KIND,
            handler: cleanup_handler,
            timeout: Duration::from_secs(60),
        });
    let worker_id = format!("worker-{}", Uuid::now_v7());
    let mut tasks = JoinSet::new();
    let max_conc = opts.concurrency.max(1);

    loop {
        while tasks.len() >= max_conc {
            let _ = tasks.join_next().await;
        }
        while let Some(res) = tasks.try_join_next() {
            let _ = res;
        }
        if shutdown.is_cancelled() {
            break;
        }
        match claim_one(&db, &worker_id, opts.lock_for).await {
            Ok(Some(job)) => {
                let def = handlers.get(job.kind.as_str()).copied();
                let db_clone = db.clone();
                tasks.spawn(execute_job(db_clone, def, job));
            }
            Ok(None) | Err(_) => {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = tokio::time::sleep(opts.poll_interval) => {}
                }
            }
        }
    }

    while tasks.join_next().await.is_some() {}
}

fn cron_field_matches(field: &str, value: u32) -> bool {
    if field == "*" {
        return true;
    }
    field.split(',').any(|part| part.parse::<u32>().ok() == Some(value))
}

fn cron_slot_key(expr: &str, now: Timestamp) -> Option<String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return None;
    }
    let dt = now.as_offset();
    let min = u32::from(dt.minute());
    let hour = u32::from(dt.hour());
    let dom = u32::from(dt.day());
    let month = u32::from(u8::from(dt.month()));
    let dow = u32::from(dt.weekday().number_days_from_sunday());
    if cron_field_matches(fields[0], min)
        && cron_field_matches(fields[1], hour)
        && cron_field_matches(fields[2], dom)
        && cron_field_matches(fields[3], month)
        && cron_field_matches(fields[4], dow)
    {
        Some(format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}",
            dt.year(),
            month,
            dom,
            hour,
            min
        ))
    } else {
        None
    }
}

pub async fn run_scheduler(
    db: Db,
    schedules: Vec<ScheduleDef>,
    clock: Arc<dyn Clock>,
    shutdown: CancellationToken,
) {
    loop {
        let now = clock.now();
        let unix_secs = now.as_offset().unix_timestamp();
        for s in &schedules {
            let dedupe = if let Some(every) = s.every {
                let period = i64::try_from(every.as_secs().max(1)).unwrap_or(1);
                let slot = unix_secs.div_euclid(period);
                Some(format!("sched:{}:{slot}", s.kind))
            } else if let Some(cron) = s.cron_utc {
                cron_slot_key(cron, now).map(|slot| format!("sched:{}:{slot}", s.kind))
            } else {
                None
            };
            if let Some(key) = dedupe
                && let Ok(mut conn) = db.pool().acquire().await
            {
                let _ = enqueue(
                    &mut conn,
                    NewJob {
                        kind: s.kind,
                        payload: Value::Object(serde_json::Map::new()),
                        run_at: Some(now),
                        dedupe_key: Some(key),
                        ..NewJob::default()
                    },
                )
                .await;
            }
        }
        tokio::select! {
            () = shutdown.cancelled() => break,
            () = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
    }
}
