//! Acceptance tests for M0-05 (platform: durable job queue, worker loop, scheduler).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-05/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/platform/Cargo.toml` [dev-dependencies]:
//! `platform = { path = ".", features = ["testing"] }`, anyhow, serde_json,
//! sqlx (features: macros, json, migrate), tokio (features: macros,
//! rt-multi-thread, sync, time), tokio-util (features: rt).
#![allow(clippy::pedantic)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use kernel::{AppError, FixedClock, Timestamp};
use platform::jobs::{
    CLEANUP_JOB_KIND, JobContext, JobError, JobHandlerDef, NewJob, QueueStats, ScheduleDef,
    WorkerOptions, backoff_cap, backoff_delay, builtin_schedules, enqueue, queue_stats,
    run_scheduler, run_worker,
};
use platform::testing::TestDb;
use platform::{Db, with_tx};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

const MAX_ERROR_BYTES: usize = 2048;
const TEST_TIMEOUT: Duration = Duration::from_secs(30);

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

fn vectors(name: &str) -> Value {
    let p = repo_root().join("testdata/vectors").join(name);
    let raw =
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()));
    serde_json::from_str(&raw).expect("valid JSON")
}

fn ts(rfc3339: &str) -> Timestamp {
    serde_json::from_value(Value::String(rfc3339.to_owned())).expect("valid RFC3339 timestamp")
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

/// Cancels `shutdown` and aborts any unjoined worker/scheduler tasks on drop.
/// Declare AFTER `TestDb` so spawned tasks release pool connections before
/// `TestDb::drop` runs, even when an assertion panics.
struct TaskGuard {
    shutdown: CancellationToken,
    handles: Vec<JoinHandle<()>>,
}

impl TaskGuard {
    fn new(shutdown: CancellationToken) -> Self {
        Self {
            shutdown,
            handles: Vec::new(),
        }
    }

    fn push(&mut self, handle: JoinHandle<()>) {
        self.handles.push(handle);
    }

    async fn stop(&mut self) {
        self.shutdown.cancel();
        let handles = std::mem::take(&mut self.handles);
        for h in handles {
            tokio::time::timeout(Duration::from_secs(10), h)
                .await
                .expect("worker/scheduler must stop promptly on shutdown")
                .expect("task must not panic");
        }
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        self.shutdown.cancel();
        for h in self.handles.drain(..) {
            h.abort();
        }
    }
}

struct GateGuard {
    token: String,
    release: Arc<Notify>,
}

impl Drop for GateGuard {
    fn drop(&mut self) {
        self.release.notify_one();
        remove_gate(&self.token);
    }
}

async fn init_runs_table(db: &Db) {
    sqlx::query(
        "create table if not exists platform.acc_job_runs (
            seq bigint generated always as identity primary key,
            job_id bigint not null,
            attempt int not null,
            marker text not null,
            idx int not null
        )",
    )
    .execute(db.pool())
    .await
    .unwrap();
}

async fn record_run(ctx: &JobContext, marker: &str, idx: i32) {
    sqlx::query(
        "insert into platform.acc_job_runs (job_id, attempt, marker, idx) values ($1, $2, $3, $4)",
    )
    .bind(ctx.job_id)
    .bind(i32::from(ctx.attempt))
    .bind(marker)
    .bind(idx)
    .execute(ctx.db.pool())
    .await
    .unwrap();
}

async fn enqueue_one(db: &Db, job: NewJob) -> Option<i64> {
    let mut conn = db.pool().acquire().await.unwrap();
    enqueue(&mut conn, job).await.unwrap()
}

async fn wait_until<F, Fut>(timeout: Duration, desc: &str, mut cond: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = (bool, String)>,
{
    let deadline = Instant::now() + timeout;
    let mut last_state = String::from("<not yet polled>");
    loop {
        let now = Instant::now();
        if now >= deadline {
            panic!("timed out after {timeout:?} waiting for: {desc}; last state: {last_state}");
        }
        let remaining = deadline - now;
        match tokio::time::timeout(remaining, cond()).await {
            Ok((true, _)) => return,
            Ok((false, state)) => {
                last_state = state;
            }
            Err(_) => {
                panic!(
                    "timed out after {timeout:?} waiting for: {desc} (poll hung); last state: {last_state}"
                );
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn fast_worker_opts(concurrency: usize) -> WorkerOptions {
    WorkerOptions {
        concurrency,
        poll_interval: Duration::from_millis(10),
        lock_for: Duration::from_secs(30),
    }
}

type GatePair = (Arc<Notify>, Arc<Notify>);
type GateMap = HashMap<String, GatePair>;

fn gates() -> &'static Mutex<GateMap> {
    static GATES: OnceLock<Mutex<GateMap>> = OnceLock::new();
    GATES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn register_gate(token: &str) -> GatePair {
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    gates()
        .lock()
        .unwrap()
        .insert(token.to_owned(), (started.clone(), release.clone()));
    (started, release)
}

fn get_gate(token: &str) -> GatePair {
    gates()
        .lock()
        .unwrap()
        .get(token)
        .cloned()
        .expect("gate registered")
}

fn remove_gate(token: &str) {
    gates().lock().unwrap().remove(token);
}

#[derive(Debug, sqlx::FromRow)]
struct JobRow {
    attempts: i32,
    max_attempts: i32,
    locked_by: Option<String>,
    last_error: Option<String>,
    is_finished: bool,
    is_dead: bool,
    is_locked: bool,
    run_at_secs_from_now: f64,
}

async fn fetch_job(db: &Db, id: i64) -> JobRow {
    sqlx::query_as(
        "select attempts::int as attempts,
                max_attempts::int as max_attempts,
                locked_by,
                last_error,
                (finished_at is not null) as is_finished,
                (dead_at is not null) as is_dead,
                (locked_until is not null) as is_locked,
                extract(epoch from (run_at - now()))::float8 as run_at_secs_from_now
         from platform.jobs
         where id = $1",
    )
    .bind(id)
    .fetch_one(db.pool())
    .await
    .unwrap()
}

/// Keeps a copy of a job each time its lock is released. The delay before a
/// retry is random and can be close to 0, so a test that reads the job itself
/// can come too late and see the next attempt.
async fn init_released_table(db: &Db) {
    sqlx::raw_sql(
        "create table platform.acc_released (like platform.jobs, released_at timestamptz);
         create function platform.acc_keep_released() returns trigger language plpgsql as $$
         begin
             insert into platform.acc_released select new.*, now();
             return null;
         end $$;
         create trigger acc_keep_released after update on platform.jobs
         for each row when (old.locked_until is not null and new.locked_until is null)
         execute function platform.acc_keep_released();",
    )
    .execute(db.pool())
    .await
    .unwrap();
}

/// The job as it was right after this attempt.
async fn job_after_attempt(db: &Db, id: i64, attempt: i32) -> JobRow {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let row = sqlx::query_as(
            "select attempts::int as attempts,
                    max_attempts::int as max_attempts,
                    locked_by,
                    last_error,
                    (finished_at is not null) as is_finished,
                    (dead_at is not null) as is_dead,
                    (locked_until is not null) as is_locked,
                    extract(epoch from (run_at - released_at))::float8 as run_at_secs_from_now
             from platform.acc_released
             where id = $1 and attempts = $2",
        )
        .bind(id)
        .bind(attempt)
        .fetch_optional(db.pool())
        .await
        .unwrap();
        if let Some(row) = row {
            return row;
        }
        if Instant::now() >= deadline {
            let job = fetch_job(db, id).await;
            panic!("attempt {attempt} not released after 5 s; job: {job:?}");
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn record_handler(
    ctx: JobContext,
    payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async move {
        let marker = payload["marker"].as_str().unwrap_or("default").to_owned();
        let idx = payload["idx"].as_i64().unwrap_or(0) as i32;
        record_run(&ctx, &marker, idx).await;
        Ok(())
    })
}

fn retry_handler(
    ctx: JobContext,
    payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async move {
        let msg = payload["msg"].as_str().unwrap_or("retry").to_owned();
        record_run(&ctx, "retry", 0).await;
        Err(JobError::Retry(anyhow!("{msg}")))
    })
}

fn permanent_handler(
    ctx: JobContext,
    payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async move {
        let msg = payload["msg"].as_str().unwrap_or("permanent").to_owned();
        record_run(&ctx, "permanent", 0).await;
        Err(JobError::Permanent(anyhow!("{msg}")))
    })
}

fn slow_handler(
    ctx: JobContext,
    _payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async move {
        record_run(&ctx, "slow", 0).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        Ok(())
    })
}

fn gated_handler(
    ctx: JobContext,
    payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async move {
        if let Some(tok) = payload["gate"].as_str() {
            let (started, release) = get_gate(tok);
            started.notify_one();
            release.notified().await;
        }
        let idx = payload["idx"].as_i64().unwrap_or(0) as i32;
        record_run(&ctx, "gated", idx).await;
        Ok(())
    })
}

fn noop_handler(
    _ctx: JobContext,
    _payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async { Ok(()) })
}

mod jobs {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rollback_means_no_job() {
        run_with_timeout("jobs::rollback_means_no_job", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            let res: Result<(), AppError> = with_tx(&t.db, |conn| {
                Box::pin(async move {
                    let id = enqueue(
                        conn,
                        NewJob {
                            kind: "acc.record",
                            payload: json!({ "marker": "rolled_back", "idx": 1 }),
                            run_at: None,
                            dedupe_key: Some("acc-rollback".into()),
                            max_attempts: 8,
                        },
                    )
                    .await
                    .map_err(AppError::internal)?;
                    assert!(id.is_some(), "enqueue inside tx returns Some(id)");
                    Err(AppError::conflict("acc.force_rollback"))
                })
            })
            .await;
            assert_eq!(res.unwrap_err().code, "acc.force_rollback");

            let count: i64 = sqlx::query_scalar("select count(*) from platform.jobs")
                .fetch_one(t.db.pool())
                .await
                .unwrap();
            assert_eq!(count, 0, "rolled-back job must not be persisted");

            let committed_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.record",
                    payload: json!({ "marker": "committed", "idx": 2 }),
                    run_at: None,
                    dedupe_key: Some("acc-rollback".into()),
                    max_attempts: 8,
                },
            )
            .await;
            assert!(
                committed_id.is_some(),
                "dedupe key from rolled-back tx must be free"
            );

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.record",
                    handler: record_handler,
                    timeout: Duration::from_secs(5),
                }],
                fast_worker_opts(2),
                shutdown,
            )));
            wait_until(Duration::from_secs(5), "committed job runs", || async {
                let n = sqlx::query_scalar::<_, i64>("select count(*) from platform.acc_job_runs")
                    .fetch_one(t.db.pool())
                    .await
                    .unwrap();
                (n >= 1, format!("acc_job_runs={n}"))
            })
            .await;
            guard.stop().await;

            let markers: Vec<String> =
                sqlx::query_scalar("select marker from platform.acc_job_runs")
                    .fetch_all(t.db.pool())
                    .await
                    .unwrap();
            assert_eq!(markers, vec!["committed".to_owned()]);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_workers_exactly_once() {
        run_with_timeout("jobs::two_workers_exactly_once", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            with_tx(&t.db, |conn| {
                Box::pin(async move {
                    for i in 0..200 {
                        enqueue(
                            conn,
                            NewJob {
                                kind: "acc.record",
                                payload: json!({ "marker": "bulk", "idx": i }),
                                run_at: None,
                                dedupe_key: None,
                                ..NewJob::default()
                            },
                        )
                        .await
                        .map_err(AppError::internal)?
                        .expect("enqueued");
                    }
                    Ok::<(), AppError>(())
                })
            })
            .await
            .unwrap();

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            let defs = || {
                vec![JobHandlerDef {
                    kind: "acc.record",
                    handler: record_handler,
                    timeout: Duration::from_secs(5),
                }]
            };
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                defs(),
                fast_worker_opts(4),
                shutdown.clone(),
            )));
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                defs(),
                fast_worker_opts(4),
                shutdown,
            )));

            wait_until(Duration::from_secs(15), "all 200 jobs finish", || async {
                let n = sqlx::query_scalar::<_, i64>(
                    "select count(*) from platform.jobs where finished_at is not null",
                )
                .fetch_one(t.db.pool())
                .await
                .unwrap();
                (n == 200, format!("finished={n}/200"))
            })
            .await;
            guard.stop().await;

            let got: Vec<i32> =
                sqlx::query_scalar("select idx from platform.acc_job_runs order by idx")
                    .fetch_all(t.db.pool())
                    .await
                    .unwrap();
            let expected: Vec<i32> = (0..200).collect();
            assert_eq!(got, expected, "every job 0..200 must run exactly once");

            let stats: QueueStats = queue_stats(&t.db).await.unwrap();
            assert_eq!(stats.pending, 0);
            assert_eq!(stats.running, 0);
            assert_eq!(stats.dead, 0);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn retry_then_dead() {
        run_with_timeout("jobs::retry_then_dead", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;
            init_released_table(&t.db).await;

            let id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.retry",
                    payload: json!({ "msg": "transient boom" }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .expect("enqueued");

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.retry",
                    handler: retry_handler,
                    timeout: Duration::from_secs(5),
                }],
                fast_worker_opts(1),
                shutdown,
            )));

            // Attempt 1: cap = 10 s (wait until lock is released after failure)
            let row1 = job_after_attempt(&t.db, id, 1).await;
            assert!(
                !row1.is_dead && !row1.is_finished,
                "not dead after attempt 1"
            );
            assert!(!row1.is_locked && row1.locked_by.is_none(), "lock cleared");
            assert!(
                row1.run_at_secs_from_now >= -2.0 && row1.run_at_secs_from_now <= 12.0,
                "attempt 1 run_at must be within [0, 10 s] jitter window, got {} s",
                row1.run_at_secs_from_now
            );
            assert!(
                row1.last_error
                    .as_deref()
                    .unwrap_or("")
                    .contains("transient boom"),
                "last_error={:?}",
                row1.last_error
            );

            // Attempt 2: make due now; cap = 20 s
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(id)
            .execute(t.db.pool())
            .await
            .unwrap();
            let row2 = job_after_attempt(&t.db, id, 2).await;
            assert!(
                !row2.is_dead && !row2.is_finished,
                "not dead after attempt 2"
            );
            assert!(!row2.is_locked && row2.locked_by.is_none(), "lock cleared");
            assert!(
                row2.run_at_secs_from_now >= -2.0 && row2.run_at_secs_from_now <= 22.0,
                "attempt 2 run_at must be within [0, 20 s] jitter window, got {} s",
                row2.run_at_secs_from_now
            );

            // Attempt 3: exhausted max_attempts -> dead
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(id)
            .execute(t.db.pool())
            .await
            .unwrap();
            wait_until(Duration::from_secs(5), "attempt 3 goes dead", || async {
                let r = fetch_job(&t.db, id).await;
                (r.is_dead, format!("{r:?}"))
            })
            .await;
            let row3 = fetch_job(&t.db, id).await;
            assert_eq!(row3.attempts, 3);
            assert_eq!(row3.max_attempts, 3);
            assert!(row3.is_dead && row3.is_finished);
            assert!(!row3.is_locked && row3.locked_by.is_none());

            // Even if run_at is moved to the past, a dead job must never run again.
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(id)
            .execute(t.db.pool())
            .await
            .unwrap();
            let sentinel = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.retry",
                    payload: json!({ "msg": "sentinel" }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 1,
                },
            )
            .await
            .unwrap();
            wait_until(Duration::from_secs(5), "sentinel processed", || async {
                let r = fetch_job(&t.db, sentinel).await;
                (r.is_dead, format!("{r:?}"))
            })
            .await;
            guard.stop().await;

            let attempts_seen: Vec<i32> = sqlx::query_scalar(
                "select attempt from platform.acc_job_runs where job_id = $1 order by seq",
            )
            .bind(id)
            .fetch_all(t.db.pool())
            .await
            .unwrap();
            assert_eq!(attempts_seen, vec![1, 2, 3]);

            let stats = queue_stats(&t.db).await.unwrap();
            assert_eq!(stats.pending, 0);
            assert_eq!(stats.running, 0);
            assert_eq!(stats.dead, 2);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn permanent_goes_dead() {
        run_with_timeout("jobs::permanent_goes_dead", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            // Byte 2048 lands mid-character inside a 3-byte Vietnamese 'ệ'
            // ("lỗi " = 6 bytes; 6 + 680 * 3 = 2046, 6 + 681 * 3 = 2049).
            let long_msg = format!("lỗi {}", "ệ".repeat(1000));
            assert!(long_msg.len() > MAX_ERROR_BYTES);

            let id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.permanent",
                    payload: json!({ "msg": long_msg }),
                    run_at: None,
                    dedupe_key: Some("perm-key".into()),
                    max_attempts: 8,
                },
            )
            .await
            .expect("enqueued");

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.permanent",
                    handler: permanent_handler,
                    timeout: Duration::from_secs(5),
                }],
                fast_worker_opts(1),
                shutdown,
            )));

            wait_until(
                Duration::from_secs(5),
                "permanent job goes dead",
                || async {
                    let r = fetch_job(&t.db, id).await;
                    (r.is_dead, format!("{r:?}"))
                },
            )
            .await;
            guard.stop().await;

            let row = fetch_job(&t.db, id).await;
            assert_eq!(row.attempts, 1, "permanent error must not be retried");
            assert!(row.is_dead && row.is_finished && !row.is_locked);
            let err_text = row.last_error.expect("last_error recorded");
            assert!(err_text.starts_with("lỗi "));
            assert!(
                (2046..=MAX_ERROR_BYTES).contains(&err_text.len()),
                "last_error must truncate on a UTF-8 boundary near {MAX_ERROR_BYTES} bytes, got {}",
                err_text.len()
            );

            let stats = queue_stats(&t.db).await.unwrap();
            assert_eq!(stats.pending, 0);
            assert_eq!(stats.running, 0);
            assert_eq!(stats.dead, 1);

            let re_enqueued = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.permanent",
                    payload: json!({ "msg": "again" }),
                    run_at: None,
                    dedupe_key: Some("perm-key".into()),
                    max_attempts: 1,
                },
            )
            .await;
            assert!(
                re_enqueued.is_some(),
                "dead job is finished, so dedupe_key may be reused"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn timeout_counts_attempt() {
        run_with_timeout("jobs::timeout_counts_attempt", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            let id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.slow",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 2,
                },
            )
            .await
            .expect("enqueued");

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            let started = Instant::now();
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.slow",
                    handler: slow_handler,
                    timeout: Duration::from_millis(150),
                }],
                fast_worker_opts(1),
                shutdown,
            )));

            // One read decides everything: the retry delay is random and can be almost 0, so a
            // second read may already see attempt 2 running.
            let first = Mutex::new(None);
            wait_until(
                Duration::from_secs(3),
                "first timed-out attempt recorded",
                || async {
                    let r = fetch_job(&t.db, id).await;
                    let state = format!("{r:?}");
                    let recorded = r.last_error.is_some();
                    *first.lock().unwrap() = Some(r);
                    (recorded, state)
                },
            )
            .await;
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "handler timeout must abort promptly, took {:?}",
                started.elapsed()
            );
            let row1 = first.into_inner().unwrap().expect("a row was read");
            let second_is_due = row1.run_at_secs_from_now <= 0.0;
            assert!(!row1.is_dead && !row1.is_finished, "{row1:?}");
            assert!(
                row1.attempts == 1 || (second_is_due && row1.attempts == 2),
                "{row1:?}"
            );
            assert!(!row1.is_locked || second_is_due, "{row1:?}");
            assert!(
                row1.last_error
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains("time"),
                "last_error should mention timeout, got {:?}",
                row1.last_error
            );

            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(id)
            .execute(t.db.pool())
            .await
            .unwrap();
            wait_until(
                Duration::from_secs(3),
                "second timeout marks job dead",
                || async {
                    let r = fetch_job(&t.db, id).await;
                    (r.is_dead, format!("{r:?}"))
                },
            )
            .await;
            guard.stop().await;

            let row2 = fetch_job(&t.db, id).await;
            assert_eq!(row2.attempts, 2);
            assert!(row2.is_dead && row2.is_finished && !row2.is_locked);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn expired_lock_reclaimed() {
        run_with_timeout("jobs::expired_lock_reclaimed", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            let expired_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.record",
                    payload: json!({ "marker": "expired", "idx": 1 }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();
            let active_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.record",
                    payload: json!({ "marker": "active", "idx": 2 }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();

            sqlx::query(
                "update platform.jobs
                 set locked_by = 'dead-worker', locked_until = now() - interval '1 second'
                 where id = $1",
            )
            .bind(expired_id)
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "update platform.jobs
                 set locked_by = 'live-worker', locked_until = now() + interval '60 seconds'
                 where id = $1",
            )
            .bind(active_id)
            .execute(t.db.pool())
            .await
            .unwrap();

            let before_stats = queue_stats(&t.db).await.unwrap();
            assert_eq!(before_stats.pending, 1, "expired lock counts as pending");
            assert_eq!(before_stats.running, 1, "unexpired lock counts as running");
            assert_eq!(before_stats.dead, 0);

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.record",
                    handler: record_handler,
                    timeout: Duration::from_secs(5),
                }],
                fast_worker_opts(2),
                shutdown,
            )));

            wait_until(
                Duration::from_secs(5),
                "expired-lock job reclaimed",
                || async {
                    let r = fetch_job(&t.db, expired_id).await;
                    (r.is_finished, format!("{r:?}"))
                },
            )
            .await;
            // Run a sentinel job to guarantee the worker polled again and skipped active_id.
            let sentinel_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.record",
                    payload: json!({ "marker": "sentinel", "idx": 3 }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();
            wait_until(Duration::from_secs(5), "sentinel completes", || async {
                let r = fetch_job(&t.db, sentinel_id).await;
                (r.is_finished, format!("{r:?}"))
            })
            .await;
            guard.stop().await;

            let active_row = fetch_job(&t.db, active_id).await;
            assert!(!active_row.is_finished);
            assert_eq!(active_row.locked_by.as_deref(), Some("live-worker"));

            let markers: Vec<String> =
                sqlx::query_scalar("select marker from platform.acc_job_runs order by idx")
                    .fetch_all(t.db.pool())
                    .await
                    .unwrap();
            assert_eq!(markers, vec!["expired".to_owned(), "sentinel".to_owned()]);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dedupe_key_blocks_duplicate() {
        run_with_timeout("jobs::dedupe_key_blocks_duplicate", async {
            let t = TestDb::new().await;

            let id1 = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.noop",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: Some("k1".into()),
                    ..NewJob::default()
                },
            )
            .await
            .expect("first enqueue succeeds");

            assert_eq!(
                enqueue_one(
                    &t.db,
                    NewJob {
                        kind: "acc.noop",
                        payload: json!({}),
                        run_at: None,
                        dedupe_key: Some("k1".into()),
                        ..NewJob::default()
                    },
                )
                .await,
                None,
                "duplicate pending dedupe_key returns None"
            );

            // Even while running (locked), duplicate dedupe_key is blocked.
            sqlx::query(
                "update platform.jobs
                 set locked_by = 'w1', locked_until = now() + interval '60 seconds'
                 where id = $1",
            )
            .bind(id1)
            .execute(t.db.pool())
            .await
            .unwrap();
            assert_eq!(
                enqueue_one(
                    &t.db,
                    NewJob {
                        kind: "acc.noop",
                        payload: json!({}),
                        run_at: None,
                        dedupe_key: Some("k1".into()),
                        ..NewJob::default()
                    },
                )
                .await,
                None,
                "duplicate running dedupe_key returns None"
            );

            // Different dedupe key succeeds.
            let id2 = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.noop",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: Some("k2".into()),
                    ..NewJob::default()
                },
            )
            .await
            .expect("different dedupe_key succeeds");
            assert_ne!(id1, id2);

            // NULL dedupe keys never collide.
            let n1 = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.noop",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();
            let n2 = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.noop",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();
            assert_ne!(n1, n2);

            // Concurrent enqueue with identical dedupe_key produces exactly one Some.
            let db_a = t.db.clone();
            let db_b = t.db.clone();
            let (ra, rb) = tokio::join!(
                enqueue_one(
                    &db_a,
                    NewJob {
                        kind: "acc.noop",
                        payload: json!({}),
                        run_at: None,
                        dedupe_key: Some("race".into()),
                        ..NewJob::default()
                    },
                ),
                enqueue_one(
                    &db_b,
                    NewJob {
                        kind: "acc.noop",
                        payload: json!({}),
                        run_at: None,
                        dedupe_key: Some("race".into()),
                        ..NewJob::default()
                    },
                ),
            );
            assert_eq!(
                usize::from(ra.is_some()) + usize::from(rb.is_some()),
                1,
                "concurrent duplicate enqueue must insert exactly one row"
            );

            // Once k1 finishes, the same dedupe_key may be enqueued again.
            sqlx::query(
                "update platform.jobs
                 set finished_at = now(), locked_by = null, locked_until = null
                 where id = $1",
            )
            .bind(id1)
            .execute(t.db.pool())
            .await
            .unwrap();
            let id3 = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.noop",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: Some("k1".into()),
                    ..NewJob::default()
                },
            )
            .await
            .expect("finished job frees dedupe_key");
            assert_ne!(id1, id3);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn scheduler_one_per_slot_two_instances() {
        run_with_timeout("jobs::scheduler_one_per_slot_two_instances", async {
            let t = TestDb::new().await;
            let t0 = ts("2030-06-15T10:00:00Z");
            let clock = Arc::new(FixedClock::new(t0));
            let schedules = || {
                vec![
                    ScheduleDef {
                        kind: "acc.tick",
                        every: Some(Duration::from_secs(600)),
                        cron_utc: None,
                    },
                    ScheduleDef {
                        kind: "acc.sentinel",
                        every: Some(Duration::from_secs(60)),
                        cron_utc: None,
                    },
                ]
            };

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_scheduler(
                t.db.clone(),
                schedules(),
                clock.clone(),
                shutdown.clone(),
            )));
            guard.push(tokio::spawn(run_scheduler(
                t.db.clone(),
                schedules(),
                clock.clone(),
                shutdown,
            )));

            let count_kind = |kind: &'static str| {
                let db = t.db.clone();
                async move {
                    sqlx::query_scalar::<_, i64>(
                        "select count(*) from platform.jobs where kind = $1",
                    )
                    .bind(kind)
                    .fetch_one(db.pool())
                    .await
                    .unwrap()
                }
            };

            wait_until(Duration::from_secs(5), "slot 1 enqueued", || async {
                let tk = count_kind("acc.tick").await;
                let st = count_kind("acc.sentinel").await;
                (tk >= 1 && st >= 1, format!("tick={tk}, sentinel={st}"))
            })
            .await;

            // Advance inside the same 600 s slot; sentinel proves both schedulers ticked again.
            clock.advance(Duration::from_secs(300));
            wait_until(
                Duration::from_secs(5),
                "sentinel advances inside same tick slot",
                || async {
                    let st = count_kind("acc.sentinel").await;
                    (st >= 2, format!("sentinel={st}"))
                },
            )
            .await;
            assert_eq!(
                count_kind("acc.tick").await,
                1,
                "two schedulers must enqueue only one acc.tick per 600 s slot"
            );

            // Advance into the next 600 s slot.
            clock.advance(Duration::from_secs(300));
            wait_until(Duration::from_secs(5), "slot 2 enqueued", || async {
                let tk = count_kind("acc.tick").await;
                let st = count_kind("acc.sentinel").await;
                (tk >= 2 && st >= 3, format!("tick={tk}, sentinel={st}"))
            })
            .await;
            guard.stop().await;

            let rows: Vec<(Option<String>, Value, i64)> = sqlx::query_as(
                "select dedupe_key, payload, extract(epoch from run_at)::bigint
                 from platform.jobs
                 where kind = 'acc.tick'
                 order by id",
            )
            .fetch_all(t.db.pool())
            .await
            .unwrap();
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|(k, _, _)| k.is_some()));
            let unique: HashSet<&str> = rows.iter().filter_map(|(k, _, _)| k.as_deref()).collect();
            assert_eq!(unique.len(), 2, "each slot must have its own dedupe_key");
            assert!(
                rows.iter().all(|(_, p, _)| *p == json!({})),
                "scheduled jobs must enqueue empty JSON object payload"
            );
            let slot1_epoch = t0.as_offset().unix_timestamp();
            assert_eq!(rows[0].2, slot1_epoch, "slot 1 run_at must use clock.now()");
            assert_eq!(
                rows[1].2,
                slot1_epoch + 600,
                "slot 2 run_at must use clock.now()"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn scheduler_cron_utc_one_per_slot() {
        run_with_timeout("jobs::scheduler_cron_utc_one_per_slot", async {
            let t = TestDb::new().await;
            let clock = Arc::new(FixedClock::new(ts("2030-06-15T19:59:00Z")));
            let schedules = || {
                vec![
                    ScheduleDef {
                        kind: "acc.daily",
                        every: None,
                        cron_utc: Some("0 20 * * *"),
                    },
                    ScheduleDef {
                        kind: "acc.pulse",
                        every: Some(Duration::from_secs(60)),
                        cron_utc: None,
                    },
                ]
            };

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_scheduler(
                t.db.clone(),
                schedules(),
                clock.clone(),
                shutdown.clone(),
            )));
            guard.push(tokio::spawn(run_scheduler(
                t.db.clone(),
                schedules(),
                clock.clone(),
                shutdown,
            )));

            let count_kind = |kind: &'static str| {
                let db = t.db.clone();
                async move {
                    sqlx::query_scalar::<_, i64>(
                        "select count(*) from platform.jobs where kind = $1",
                    )
                    .bind(kind)
                    .fetch_one(db.pool())
                    .await
                    .unwrap()
                }
            };

            wait_until(Duration::from_secs(5), "pulse at 19:59 UTC", || async {
                let p = count_kind("acc.pulse").await;
                (p >= 1, format!("pulse={p}"))
            })
            .await;
            assert_eq!(
                count_kind("acc.daily").await,
                0,
                "cron 0 20 * * * must not fire at 19:59 UTC"
            );

            // 20:00 UTC: fires once across two schedulers.
            clock.advance(Duration::from_secs(60));
            wait_until(
                Duration::from_secs(5),
                "daily fires at 20:00 UTC",
                || async {
                    let d = count_kind("acc.daily").await;
                    let p = count_kind("acc.pulse").await;
                    (d >= 1 && p >= 2, format!("daily={d}, pulse={p}"))
                },
            )
            .await;
            assert_eq!(count_kind("acc.daily").await, 1);

            // 20:01 UTC: new pulse slot, same daily slot -> must not double-fire.
            clock.advance(Duration::from_secs(60));
            wait_until(
                Duration::from_secs(5),
                "pulse advances to 20:01 UTC",
                || async {
                    let p = count_kind("acc.pulse").await;
                    (p >= 3, format!("pulse={p}"))
                },
            )
            .await;
            assert_eq!(count_kind("acc.daily").await, 1);

            // Next day 20:00 UTC: fires second time.
            clock.advance(Duration::from_secs(23 * 3600 + 59 * 60));
            wait_until(
                Duration::from_secs(5),
                "daily fires next day at 20:00 UTC",
                || async {
                    let d = count_kind("acc.daily").await;
                    (d >= 2, format!("daily={d}"))
                },
            )
            .await;
            guard.stop().await;

            let keys: Vec<Option<String>> =
                sqlx::query_scalar("select dedupe_key from platform.jobs where kind = 'acc.daily'")
                    .fetch_all(t.db.pool())
                    .await
                    .unwrap();
            assert_eq!(keys.len(), 2);
            assert!(keys.iter().all(Option::is_some));
            let unique: HashSet<&str> = keys.iter().filter_map(Option::as_deref).collect();
            assert_eq!(
                unique.len(),
                2,
                "each cron slot must have its own dedupe_key"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn graceful_shutdown() {
        run_with_timeout("jobs::graceful_shutdown", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            let token = format!("shutdown_{}", std::process::id());
            let (started, release) = register_gate(&token);
            let _gate_guard = GateGuard {
                token: token.clone(),
                release: release.clone(),
            };

            let id_a = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.gated",
                    payload: json!({ "gate": token, "idx": 1 }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();
            let id_b = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.gated",
                    payload: json!({ "idx": 2 }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();
            // Ensure id_a is claimed first by placing id_b slightly later in run_at.
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '10 seconds' where id = $1",
            )
            .bind(id_a)
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(id_b)
            .execute(t.db.pool())
            .await
            .unwrap();

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            let worker_handle = tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.gated",
                    handler: gated_handler,
                    timeout: Duration::from_secs(5),
                }],
                fast_worker_opts(1),
                shutdown.clone(),
            ));
            guard.push(worker_handle);

            tokio::time::timeout(Duration::from_secs(5), started.notified())
                .await
                .expect("job A started");

            shutdown.cancel();
            // Confirm worker is still waiting for in-flight job A before releasing it.
            assert!(
                !guard.handles[0].is_finished(),
                "worker must wait for in-flight job A before exiting"
            );
            release.notify_one();
            guard.stop().await;

            let row_a = fetch_job(&t.db, id_a).await;
            let row_b = fetch_job(&t.db, id_b).await;
            assert!(row_a.is_finished && !row_a.is_dead, "job A must finish");
            assert!(
                !row_b.is_finished && !row_b.is_locked && row_b.attempts == 0,
                "job B must not be claimed during shutdown: {row_b:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cleanup_deletes_old_finished() {
        run_with_timeout("jobs::cleanup_deletes_old_finished", async {
            let t = TestDb::new().await;

            let schedules = builtin_schedules();
            assert!(
                schedules.iter().any(|s| s.kind == CLEANUP_JOB_KIND),
                "builtin_schedules must include {CLEANUP_JOB_KIND}"
            );

            let old_done = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.old_done",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();
            let old_dead = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.old_dead",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();
            let recent_done = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.recent_done",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();
            let recent_dead = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.recent_dead",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();
            let old_unfinished = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.old_unfinished",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();

            sqlx::query(
                "update platform.jobs
                 set finished_at = now() - interval '7 days 1 minute'
                 where id = $1",
            )
            .bind(old_done)
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "update platform.jobs
                 set finished_at = now() - interval '7 days 1 minute',
                     dead_at = now() - interval '7 days 1 minute'
                 where id = $1",
            )
            .bind(old_dead)
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "update platform.jobs
                 set finished_at = now() - interval '6 days 23 hours 55 minutes'
                 where id = $1",
            )
            .bind(recent_done)
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "update platform.jobs
                 set finished_at = now() - interval '6 days 23 hours 55 minutes',
                     dead_at = now() - interval '6 days 23 hours 55 minutes'
                 where id = $1",
            )
            .bind(recent_dead)
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "update platform.jobs
                 set created_at = now() - interval '30 days', run_at = now() + interval '1 hour'
                 where id = $1",
            )
            .bind(old_unfinished)
            .execute(t.db.pool())
            .await
            .unwrap();

            let cleanup_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: CLEANUP_JOB_KIND,
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap();

            // Empty caller registry proves jobs.cleanup is registered built-in.
            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![],
                fast_worker_opts(1),
                shutdown,
            )));
            wait_until(Duration::from_secs(5), "jobs.cleanup finishes", || async {
                let r = fetch_job(&t.db, cleanup_id).await;
                (r.is_finished, format!("{r:?}"))
            })
            .await;
            guard.stop().await;

            let remaining: HashSet<i64> =
                sqlx::query_scalar::<_, i64>("select id from platform.jobs")
                    .fetch_all(t.db.pool())
                    .await
                    .unwrap()
                    .into_iter()
                    .collect();
            assert!(!remaining.contains(&old_done), "old finished job deleted");
            assert!(!remaining.contains(&old_dead), "old dead job deleted");
            assert!(
                remaining.contains(&recent_done),
                "finished job < 7 days kept"
            );
            assert!(remaining.contains(&recent_dead), "dead job < 7 days kept");
            assert!(
                remaining.contains(&old_unfinished),
                "unfinished job kept regardless of age"
            );
            assert!(remaining.contains(&cleanup_id), "cleanup job itself kept");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unknown_kind_goes_dead() {
        run_with_timeout("jobs::unknown_kind_goes_dead", async {
            let t = TestDb::new().await;
            let id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.does_not_exist",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 8,
                },
            )
            .await
            .unwrap();

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![],
                fast_worker_opts(1),
                shutdown,
            )));
            wait_until(Duration::from_secs(5), "unknown job goes dead", || async {
                let r = fetch_job(&t.db, id).await;
                (r.is_dead, format!("{r:?}"))
            })
            .await;
            guard.stop().await;

            let row = fetch_job(&t.db, id).await;
            assert!(row.is_dead && row.is_finished && !row.is_locked);
            assert_eq!(row.attempts, 1);
            assert!(
                !row.last_error.as_deref().unwrap_or("").is_empty(),
                "last_error explains unknown kind"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn future_run_at_waits() {
        run_with_timeout("jobs::future_run_at_waits", async {
            let t = TestDb::new().await;
            init_runs_table(&t.db).await;

            let future_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.record",
                    payload: json!({ "marker": "future", "idx": 1 }),
                    run_at: Some(Timestamp::now().add(Duration::from_secs(60))),
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();
            let now_id = enqueue_one(
                &t.db,
                NewJob {
                    kind: "acc.record",
                    payload: json!({ "marker": "now", "idx": 2 }),
                    run_at: None,
                    dedupe_key: None,
                    max_attempts: 3,
                },
            )
            .await
            .unwrap();

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                vec![JobHandlerDef {
                    kind: "acc.record",
                    handler: record_handler,
                    timeout: Duration::from_secs(5),
                }],
                fast_worker_opts(2),
                shutdown,
            )));
            wait_until(Duration::from_secs(5), "immediate job runs", || async {
                let r = fetch_job(&t.db, now_id).await;
                (r.is_finished, format!("{r:?}"))
            })
            .await;
            guard.stop().await;

            let future_row = fetch_job(&t.db, future_id).await;
            assert!(
                !future_row.is_finished && !future_row.is_locked && future_row.attempts == 0,
                "future job must wait until run_at"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn queue_stats_counts_accurately() {
        run_with_timeout("jobs::queue_stats_counts_accurately", async {
            let t = TestDb::new().await;
            let ids: Vec<i64> = futures_ids(&t.db, 6).await;

            // ids[0]: due pending
            // ids[1]: future pending
            sqlx::query(
                "update platform.jobs set run_at = now() + interval '1 hour' where id = $1",
            )
            .bind(ids[1])
            .execute(t.db.pool())
            .await
            .unwrap();
            // ids[2]: expired lock (counts as pending)
            sqlx::query(
                "update platform.jobs
                 set locked_by = 'old', locked_until = now() - interval '1 second'
                 where id = $1",
            )
            .bind(ids[2])
            .execute(t.db.pool())
            .await
            .unwrap();
            // ids[3]: active lock (counts as running)
            sqlx::query(
                "update platform.jobs
                 set locked_by = 'live', locked_until = now() + interval '60 seconds'
                 where id = $1",
            )
            .bind(ids[3])
            .execute(t.db.pool())
            .await
            .unwrap();
            // ids[4]: dead (counts as dead only)
            sqlx::query(
                "update platform.jobs set finished_at = now(), dead_at = now() where id = $1",
            )
            .bind(ids[4])
            .execute(t.db.pool())
            .await
            .unwrap();
            // ids[5]: succeeded (counts in none)
            sqlx::query("update platform.jobs set finished_at = now() where id = $1")
                .bind(ids[5])
                .execute(t.db.pool())
                .await
                .unwrap();

            let stats = queue_stats(&t.db).await.unwrap();
            assert_eq!(stats.pending, 3, "due + future + expired-lock = 3 pending");
            assert_eq!(stats.running, 1, "active lock = 1 running");
            assert_eq!(stats.dead, 1, "dead = 1");
        })
        .await;
    }

    #[test]
    fn backoff_full_jitter_bounds() {
        const SAMPLES: usize = 10_000;
        for (attempt, expected_cap_secs) in [(1_u16, 10_u64), (3_u16, 40_u64), (10_u16, 3600_u64)] {
            let cap = Duration::from_secs(expected_cap_secs);
            let cap_f = cap.as_secs_f64();
            let mut sum = 0.0_f64;
            let mut bottom_q = 0_usize;
            let mut top_q = 0_usize;
            for _ in 0..SAMPLES {
                let d = backoff_delay(attempt);
                assert!(
                    d <= cap,
                    "attempt {attempt}: delay {d:?} exceeded cap {cap:?}"
                );
                let s = d.as_secs_f64();
                sum += s;
                if s < cap_f * 0.25 {
                    bottom_q += 1;
                } else if s > cap_f * 0.75 {
                    top_q += 1;
                }
            }
            let mean = sum / (SAMPLES as f64);
            let expected_mean = cap_f / 2.0;
            let rel_err = (mean - expected_mean).abs() / expected_mean;
            assert!(
                rel_err <= 0.05,
                "attempt {attempt}: mean {mean:.3}s must be within 5% of {expected_mean:.3}s (rel_err={rel_err:.4})"
            );
            assert!(
                (1_500..=3_500).contains(&bottom_q) && (1_500..=3_500).contains(&top_q),
                "attempt {attempt}: full jitter must span [0, cap] uniformly (bottom_q={bottom_q}, top_q={top_q} of {SAMPLES})"
            );
        }
    }

    #[test]
    fn vectors_backoff_cap() {
        let doc = vectors("jobs.backoff_cap.json");
        let cases = doc["cases"].as_array().expect("cases array");
        assert!(!cases.is_empty(), "vectors file must contain cases");
        for case in cases {
            let attempt = u16::try_from(case["attempt"].as_u64().unwrap()).unwrap();
            let want = Duration::from_secs(case["cap_seconds"].as_u64().unwrap());
            let got = backoff_cap(attempt);
            assert_eq!(got, want, "attempt={attempt}");
        }
        // Boundary / overflow safety beyond the vector table.
        assert_eq!(backoff_cap(0), Duration::from_secs(5), "attempt=0");
        for huge in [63_u16, 64, 100, u16::MAX] {
            assert_eq!(
                backoff_cap(huge),
                Duration::from_secs(3600),
                "attempt={huge} must saturate at 3600 s without overflow"
            );
        }
    }

    /// Resource budget from M0-05 spec: >= 200 jobs/s across 2 workers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn budget_throughput_1000_jobs() {
        run_with_timeout("jobs::budget_throughput_1000_jobs", async {
            let t = TestDb::new().await;
            with_tx(&t.db, |conn| {
                Box::pin(async move {
                    for _ in 0..1000 {
                        enqueue(
                            conn,
                            NewJob {
                                kind: "acc.noop",
                                payload: json!({}),
                                run_at: None,
                                dedupe_key: None,
                                ..NewJob::default()
                            },
                        )
                        .await
                        .map_err(AppError::internal)?
                        .expect("enqueued");
                    }
                    Ok::<(), AppError>(())
                })
            })
            .await
            .unwrap();

            let before = queue_stats(&t.db).await.unwrap();
            assert_eq!(before.pending, 1000);
            assert_eq!(before.running, 0);
            assert_eq!(before.dead, 0);

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            let defs = || {
                vec![JobHandlerDef {
                    kind: "acc.noop",
                    handler: noop_handler,
                    timeout: Duration::from_secs(5),
                }]
            };
            let started = Instant::now();
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                defs(),
                fast_worker_opts(4),
                shutdown.clone(),
            )));
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                defs(),
                fast_worker_opts(4),
                shutdown,
            )));
            wait_until(
                Duration::from_secs(10),
                "1,000 no-op jobs finish",
                || async {
                    let n = sqlx::query_scalar::<_, i64>(
                        "select count(*) from platform.jobs where finished_at is not null",
                    )
                    .fetch_one(t.db.pool())
                    .await
                    .unwrap();
                    (n == 1000, format!("finished={n}/1000"))
                },
            )
            .await;
            let elapsed = started.elapsed();
            guard.stop().await;

            let throughput = 1000.0 / elapsed.as_secs_f64();
            assert!(
                throughput >= 200.0,
                "expected >= 200 jobs/s across 2 workers, got {throughput:.1} jobs/s ({elapsed:?})"
            );
            let after = queue_stats(&t.db).await.unwrap();
            assert_eq!(after.pending, 0);
            assert_eq!(after.running, 0);
            assert_eq!(after.dead, 0);
        })
        .await;
    }
}

async fn futures_ids(db: &Db, n: usize) -> Vec<i64> {
    let mut ids = Vec::with_capacity(n);
    for _ in 0..n {
        ids.push(
            enqueue_one(
                db,
                NewJob {
                    kind: "acc.noop",
                    payload: json!({}),
                    run_at: None,
                    dedupe_key: None,
                    ..NewJob::default()
                },
            )
            .await
            .unwrap(),
        );
    }
    ids
}
