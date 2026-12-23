//! Acceptance tests for M0-05a (job queue safety: slots, fencing, crashes, retry horizon).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-05a/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use kernel::{FixedClock, Timestamp};
use platform::jobs::{
    JobContext, JobError, JobHandlerDef, NewJob, ScheduleDef, WorkerOptions, enqueue,
    run_scheduler, run_worker,
};
use platform::testing::TestDb;
use platform::{Config, Db};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

type HandlerFuture = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'static>>;

const CHILD_ENV: &str = "VOCUC_ACC_M0_05A_CHILD_DB";

fn ts(rfc3339: &str) -> Timestamp {
    serde_json::from_value(Value::String(rfc3339.to_owned())).expect("valid RFC3339 timestamp")
}

async fn within<F: Future<Output = ()>>(name: &str, fut: F) {
    tokio::time::timeout(Duration::from_secs(60), fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out"));
}

/// Stops workers and schedulers even when an assertion panics. Declare after `TestDb`.
struct Tasks {
    shutdown: CancellationToken,
    handles: Vec<JoinHandle<()>>,
}

impl Tasks {
    fn new() -> Self {
        Self {
            shutdown: CancellationToken::new(),
            handles: Vec::new(),
        }
    }

    fn scheduler(&mut self, db: &Db, schedules: Vec<ScheduleDef>, clock: &Arc<FixedClock>) {
        self.handles.push(tokio::spawn(run_scheduler(
            db.clone(),
            schedules,
            clock.clone(),
            self.shutdown.clone(),
        )));
    }

    fn worker(&mut self, db: &Db, handlers: Vec<JobHandlerDef>, lock_for: Duration) {
        self.handles.push(tokio::spawn(run_worker(
            db.clone(),
            handlers,
            WorkerOptions {
                concurrency: 1,
                poll_interval: Duration::from_millis(10),
                lock_for,
            },
            self.shutdown.clone(),
        )));
    }

    async fn stop(&mut self) {
        self.shutdown.cancel();
        for h in std::mem::take(&mut self.handles) {
            tokio::time::timeout(Duration::from_secs(10), h)
                .await
                .expect("stops promptly")
                .expect("does not panic");
        }
        self.shutdown = CancellationToken::new();
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        self.shutdown.cancel();
        for h in self.handles.drain(..) {
            h.abort();
        }
    }
}

async fn eventually<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check().await {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn count(db: &Db, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db.pool()).await.unwrap()
}

async fn exec(db: &Db, sql: &str) {
    sqlx::query(sql).execute(db.pool()).await.unwrap();
}

async fn add(db: &Db, kind: &'static str, payload: Value, max_attempts: u16) -> i64 {
    let mut conn = db.pool().acquire().await.unwrap();
    let job = NewJob {
        kind,
        payload,
        run_at: None,
        dedupe_key: None,
        max_attempts,
    };
    enqueue(&mut conn, job).await.unwrap().expect("enqueued")
}

fn every(kind: &'static str, secs: u64) -> ScheduleDef {
    ScheduleDef {
        kind,
        every: Some(Duration::from_secs(secs)),
        cron_utc: None,
    }
}

fn handler(
    kind: &'static str,
    handler: fn(JobContext, Value) -> HandlerFuture,
    secs: u64,
) -> JobHandlerDef {
    JobHandlerDef {
        kind,
        handler,
        timeout: Duration::from_secs(secs),
    }
}

fn ok(_ctx: JobContext, _payload: Value) -> HandlerFuture {
    Box::pin(async { Ok(()) })
}

fn fail(_ctx: JobContext, _payload: Value) -> HandlerFuture {
    Box::pin(async { Err(JobError::Retry(anyhow!("reported failure"))) })
}

fn abort(_ctx: JobContext, _payload: Value) -> HandlerFuture {
    Box::pin(async { std::process::abort() })
}

type Gate = (Arc<Notify>, Arc<Notify>);

fn gate(name: &str) -> Gate {
    static GATES: OnceLock<Mutex<HashMap<String, Gate>>> = OnceLock::new();
    GATES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .entry(name.to_owned())
        .or_default()
        .clone()
}

/// Waits inside the handler until the test opens the gate, then succeeds or fails.
fn gated(_ctx: JobContext, payload: Value) -> HandlerFuture {
    Box::pin(async move {
        let (started, release) = gate(payload["gate"].as_str().unwrap());
        started.notify_one();
        release.notified().await;
        match payload["then"].as_str() {
            Some("fail") => Err(JobError::Permanent(anyhow!("late failure"))),
            _ => Ok(()),
        }
    })
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Row {
    attempts: i32,
    lost_runs: i32,
    locked_by: Option<String>,
    finished: bool,
    dead: bool,
    last_error: Option<String>,
}

async fn row(db: &Db, id: i64) -> Row {
    sqlx::query_as(
        "select attempts, lost_runs, locked_by, finished_at is not null as finished,
                dead_at is not null as dead, last_error
         from platform.jobs where id = $1",
    )
    .bind(id)
    .fetch_one(db.pool())
    .await
    .unwrap()
}

/// In the past: a scheduled job is due as soon as it is enqueued.
const T0: &str = "2020-06-15T10:00:00Z";

/// Jobs of `acc.beat` prove that the scheduler really looped again: it has a new
/// slot every minute of the fixed clock, while `acc.tick` stays in one slot.
async fn loop_scheduler(t: &TestDb, clock: &FixedClock, minutes: u32) {
    for _ in 0..minutes {
        let before = count(
            &t.db,
            "select count(*) from platform.jobs where kind = 'acc.beat'",
        )
        .await;
        clock.advance(Duration::from_secs(60));
        eventually("the scheduler loops", || async {
            count(
                &t.db,
                "select count(*) from platform.jobs where kind = 'acc.beat'",
            )
            .await
                > before
        })
        .await;
    }
}

const TICKS: &str = "select count(*) from platform.jobs where kind = 'acc.tick'";
const OPEN_TICKS: &str =
    "select count(*) from platform.jobs where kind = 'acc.tick' and finished_at is null";

fn workers() -> Vec<JobHandlerDef> {
    vec![handler("acc.tick", ok, 5), handler("acc.beat", ok, 5)]
}

mod slots {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn not_repeated_after_finish() {
        within("slots::not_repeated_after_finish", async {
            let t = TestDb::new().await;
            let clock = Arc::new(FixedClock::new(ts(T0)));
            let mut tasks = Tasks::new();
            tasks.worker(&t.db, workers(), Duration::from_secs(30));
            tasks.scheduler(
                &t.db,
                vec![every("acc.tick", 3600), every("acc.beat", 60)],
                &clock,
            );
            eventually("the first tick finishes", || async {
                count(&t.db, TICKS).await == 1 && count(&t.db, OPEN_TICKS).await == 0
            })
            .await;
            loop_scheduler(&t, &clock, 5).await;
            assert_eq!(count(&t.db, TICKS).await, 1, "same slot, job finished");
            // Into the next hour.
            clock.advance(Duration::from_secs(3300));
            eventually("the next slot is enqueued", || async {
                count(&t.db, TICKS).await == 2
            })
            .await;
            tasks.stop().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cron_not_repeated_after_finish() {
        within("slots::cron_not_repeated_after_finish", async {
            let t = TestDb::new().await;
            // 10:00:00; the cron slot is the whole minute 10:00.
            let clock = Arc::new(FixedClock::new(ts(T0)));
            let mut tasks = Tasks::new();
            tasks.worker(&t.db, workers(), Duration::from_secs(30));
            let cron = ScheduleDef {
                kind: "acc.tick",
                every: None,
                cron_utc: Some("0 * * * *"),
            };
            tasks.scheduler(&t.db, vec![cron, every("acc.beat", 1)], &clock);
            eventually("the first tick finishes", || async {
                count(&t.db, TICKS).await == 1 && count(&t.db, OPEN_TICKS).await == 0
            })
            .await;
            for second in 1..=5 {
                clock.advance(Duration::from_secs(1));
                eventually("the scheduler loops", || async {
                    count(
                        &t.db,
                        "select count(*) from platform.jobs where kind = 'acc.beat'",
                    )
                    .await
                        > second
                })
                .await;
            }
            assert_eq!(count(&t.db, TICKS).await, 1, "10:00:05 is the same minute");
            clock.advance(Duration::from_secs(3595));
            eventually("11:00 is a new slot", || async {
                count(&t.db, TICKS).await == 2
            })
            .await;
            tasks.stop().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn second_scheduler_and_restart() {
        within("slots::second_scheduler_and_restart", async {
            let t = TestDb::new().await;
            let clock = Arc::new(FixedClock::new(ts(T0)));
            let schedules = || vec![every("acc.tick", 3600), every("acc.beat", 60)];
            let mut tasks = Tasks::new();
            tasks.worker(&t.db, workers(), Duration::from_secs(30));
            tasks.scheduler(&t.db, schedules(), &clock);
            eventually("the first tick finishes", || async {
                count(&t.db, TICKS).await == 1 && count(&t.db, OPEN_TICKS).await == 0
            })
            .await;
            tasks.scheduler(&t.db, schedules(), &clock);
            loop_scheduler(&t, &clock, 3).await;
            assert_eq!(count(&t.db, TICKS).await, 1, "a second scheduler");
            tasks.stop().await;

            // The cleanup job removes finished rows; the slot must not depend on them.
            exec(&t.db, "delete from platform.jobs where kind = 'acc.tick'").await;
            tasks.scheduler(&t.db, schedules(), &clock);
            loop_scheduler(&t, &clock, 3).await;
            assert_eq!(count(&t.db, TICKS).await, 0, "a restart in the same slot");
            tasks.stop().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn enqueue_failure_keeps_slot_open() {
        within("slots::enqueue_failure_keeps_slot_open", async {
            let t = TestDb::new().await;
            exec(
                &t.db,
                "alter table platform.jobs add constraint acc_no_tick
                 check (kind <> 'acc.tick') not valid",
            )
            .await;
            let clock = Arc::new(FixedClock::new(ts(T0)));
            let mut tasks = Tasks::new();
            tasks.scheduler(
                &t.db,
                vec![every("acc.tick", 3600), every("acc.beat", 60)],
                &clock,
            );
            loop_scheduler(&t, &clock, 2).await;
            assert_eq!(count(&t.db, TICKS).await, 0);
            exec(
                &t.db,
                "alter table platform.jobs drop constraint acc_no_tick",
            )
            .await;
            eventually("the slot is still open", || async {
                count(&t.db, TICKS).await == 1
            })
            .await;
            tasks.stop().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clock_backwards_enqueues_nothing() {
        within("slots::clock_backwards_enqueues_nothing", async {
            let t = TestDb::new().await;
            let now = Arc::new(FixedClock::new(ts(T0)));
            let mut tasks = Tasks::new();
            tasks.scheduler(&t.db, vec![every("acc.tick", 60)], &now);
            eventually("the first tick", || async {
                count(&t.db, TICKS).await == 1
            })
            .await;
            tasks.stop().await;
            let earlier = Arc::new(FixedClock::new(ts("2020-06-15T09:00:00Z")));
            tasks.scheduler(
                &t.db,
                vec![every("acc.tick", 60), every("acc.beat", 60)],
                &earlier,
            );
            loop_scheduler(&t, &earlier, 3).await;
            assert_eq!(count(&t.db, TICKS).await, 1);
            tasks.stop().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_row_per_schedule() {
        within("slots::one_row_per_schedule", async {
            let t = TestDb::new().await;
            let clock = Arc::new(FixedClock::new(ts(T0)));
            let mut tasks = Tasks::new();
            // The same kind on two schedules: each keeps its own slot.
            let cron = ScheduleDef {
                kind: "acc.tick",
                every: None,
                cron_utc: Some("* * * * *"),
            };
            tasks.scheduler(
                &t.db,
                vec![every("acc.tick", 3600), cron, every("acc.beat", 60)],
                &clock,
            );
            loop_scheduler(&t, &clock, 4).await;
            tasks.stop().await;
            let rows: Vec<(String, i64)> = sqlx::query_as(
                "select schedule, last_slot from platform.schedule_slots order by schedule",
            )
            .fetch_all(t.db.pool())
            .await
            .unwrap();
            let minute = ts(T0).as_offset().unix_timestamp() / 60 + 4;
            assert_eq!(
                rows,
                vec![
                    ("acc.beat:every:60".to_owned(), minute),
                    ("acc.tick:cron:* * * * *".to_owned(), minute),
                    ("acc.tick:every:3600".to_owned(), minute / 60),
                ]
            );
        })
        .await;
    }
}

mod lease {
    use super::*;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// One log for the whole test binary; tests read only the lines of their own job.
    fn log() -> &'static Log {
        static LOG: OnceLock<Log> = OnceLock::new();
        LOG.get_or_init(|| {
            let log = Log::default();
            let writer = log.clone();
            tracing_subscriber::fmt()
                .json()
                .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
                .with_writer(move || writer.clone())
                .init();
            log
        })
    }

    fn warnings_about(job_id: i64) -> usize {
        let text = String::from_utf8(log().0.lock().unwrap().clone()).unwrap();
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["level"] == "WARN" && line["fields"]["job_id"] == job_id)
            .count()
    }

    async fn stale_worker_changes_nothing(then: &'static str, name: &'static str) -> (Row, Row) {
        // Every database numbers its jobs from 1, but the log is shared: use separate ranges.
        static NEXT_ID: AtomicI64 = AtomicI64::new(1_000_000);
        let first_id = NEXT_ID.fetch_add(1_000, Ordering::SeqCst);
        let restart = format!("alter table platform.jobs alter column id restart with {first_id}");
        log();
        let t = TestDb::new().await;
        exec(&t.db, &restart).await;
        let (started, release) = gate(name);
        let id = add(&t.db, "acc.gated", json!({ "gate": name, "then": then }), 3).await;
        let mut tasks = Tasks::new();
        let handlers = vec![handler("acc.gated", gated, 30), handler("acc.after", ok, 5)];
        tasks.worker(&t.db, handlers, Duration::from_secs(30));
        tokio::time::timeout(Duration::from_secs(10), started.notified())
            .await
            .expect("the handler started");
        // Another worker with the same name takes the job over, as after an expired lease.
        sqlx::query(
            "update platform.jobs set attempts = attempts + 1, lost_runs = lost_runs + 1,
                    locked_until = now() + interval '10 minutes'
             where id = $1",
        )
        .bind(id)
        .execute(t.db.pool())
        .await
        .unwrap();
        let taken_over = row(&t.db, id).await;
        release.notify_one();
        // One slot: this second job runs only after the stale worker tried to report.
        let after = add(&t.db, "acc.after", json!({}), 3).await;
        eventually("the worker moved on", || async {
            row(&t.db, after).await.finished
        })
        .await;
        tasks.stop().await;
        assert_eq!(warnings_about(id), 1, "the dropped result is logged");
        assert_eq!(warnings_about(after), 0, "a normal result is not");
        (taken_over, row(&t.db, id).await)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stale_worker_cannot_finish() {
        let (before, after) =
            stale_worker_changes_nothing("ok", "lease::stale_worker_cannot_finish").await;
        assert_eq!(before.attempts, 2);
        assert!(before.locked_by.is_some());
        assert_eq!(after, before);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn stale_worker_cannot_fail() {
        let (before, after) =
            stale_worker_changes_nothing("fail", "lease::stale_worker_cannot_fail").await;
        assert!(!before.dead && !before.finished);
        assert_eq!(after, before);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn covers_longest_timeout() {
        within("lease::covers_longest_timeout", async {
            let t = TestDb::new().await;
            for (n, timeout, lock_for, at_least) in [
                (1, 100, 1, 130.0),
                (2, 5, 600, 600.0), // lock_for wins when it is longer
            ] {
                let name = format!("lease::covers_longest_timeout:{n}");
                let (started, release) = gate(&name);
                let id = add(&t.db, "acc.gated", json!({ "gate": name }), 3).await;
                let mut tasks = Tasks::new();
                tasks.worker(
                    &t.db,
                    vec![
                        handler("acc.gated", gated, 5),
                        handler("acc.long", ok, timeout),
                    ],
                    Duration::from_secs(lock_for),
                );
                tokio::time::timeout(Duration::from_secs(10), started.notified())
                    .await
                    .expect("the handler started");
                let left: f64 = sqlx::query_scalar(
                    "select extract(epoch from locked_until - now())::float8
                     from platform.jobs where id = $1",
                )
                .bind(id)
                .fetch_one(t.db.pool())
                .await
                .unwrap();
                release.notify_one();
                tasks.stop().await;
                assert!(
                    (at_least - 5.0..=at_least).contains(&left),
                    "case {n}: lease of {left:.0} s, expected about {at_least} s"
                );
            }
        })
        .await;
    }
}

mod crash {
    use super::*;

    /// Not a test of its own when run normally: `aborting_job_goes_dead` starts this
    /// binary again with `CHILD_ENV` set, and the handler then aborts the process.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worker_process_entry() {
        let url = std::env::var(CHILD_ENV);
        if let Ok(url) = &url {
            let env = HashMap::from([
                ("VOCUC_DATABASE_URL".to_owned(), url.clone()),
                (
                    "VOCUC_PUBLIC_ORIGIN".to_owned(),
                    "http://localhost".to_owned(),
                ),
            ]);
            let db = Db::connect(&Config::from_map(&env).unwrap()).await.unwrap();
            let mut tasks = Tasks::new();
            tasks.worker(
                &db,
                vec![handler("acc.abort", abort, 5)],
                Duration::from_secs(30),
            );
            // pack-lint: allow-sleep the handler must abort this process first
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
        assert!(url.is_err(), "the handler should have aborted this process");
    }

    fn crash_one_worker(t: &TestDb) {
        let mut url = url::Url::parse(&std::env::var("VOCUC_TEST_DATABASE_URL").unwrap()).unwrap();
        url.set_path(&format!("/{}", t.name()));
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "crash::worker_process_entry",
                "--exact",
                "--include-ignored",
            ])
            .env(CHILD_ENV, url.as_str())
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            None,
            "the worker process must die from a signal: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    const EXPIRE: &str = "update platform.jobs set locked_until = now() - interval '1 second'
                          where finished_at is null and locked_until is not null";

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn aborting_job_goes_dead() {
        within("crash::aborting_job_goes_dead", async {
            let t = TestDb::new().await;
            let id = add(&t.db, "acc.abort", json!({}), 60).await;
            for crash in 1..=5 {
                tokio::task::block_in_place(|| crash_one_worker(&t));
                let r = row(&t.db, id).await;
                assert_eq!((r.attempts, r.lost_runs), (crash, crash - 1));
                assert!(!r.finished && r.locked_by.is_some(), "{r:?}");
                exec(&t.db, EXPIRE).await;
            }
            // A sixth worker with a harmless handler: the job must not run again.
            static RUNS: AtomicI64 = AtomicI64::new(0);
            fn counting(_ctx: JobContext, _payload: Value) -> HandlerFuture {
                Box::pin(async {
                    RUNS.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })
            }
            let mut tasks = Tasks::new();
            tasks.worker(
                &t.db,
                vec![handler("acc.abort", counting, 5)],
                Duration::from_secs(30),
            );
            eventually("the job goes dead", || async { row(&t.db, id).await.dead }).await;
            tasks.stop().await;
            assert_eq!(RUNS.load(Ordering::SeqCst), 0);
            let r = row(&t.db, id).await;
            assert!(r.finished && r.locked_by.is_none(), "{r:?}");
            assert!(
                r.last_error.unwrap_or_default().contains("worker"),
                "the error says that the worker was lost"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lost_on_last_attempt_goes_dead() {
        within("crash::lost_on_last_attempt_goes_dead", async {
            let t = TestDb::new().await;
            for (max_attempts, attempts, lost, expect_dead) in [
                (3_u16, 3, 0, true), // killed on its last attempt
                (3, 2, 0, false),    // one attempt left
                (60, 20, 3, false),  // a fourth loss is still allowed
                (60, 20, 4, true),   // the fifth is not
            ] {
                let id = add(&t.db, "acc.work", json!({}), max_attempts).await;
                sqlx::query(
                    "update platform.jobs set attempts = $2, lost_runs = $3,
                            locked_by = 'gone', locked_until = now() - interval '1 second'
                     where id = $1",
                )
                .bind(id)
                .bind(attempts)
                .bind(lost)
                .execute(t.db.pool())
                .await
                .unwrap();
                let mut tasks = Tasks::new();
                tasks.worker(
                    &t.db,
                    vec![handler("acc.work", ok, 5)],
                    Duration::from_secs(30),
                );
                eventually("the job ends", || async { row(&t.db, id).await.finished }).await;
                tasks.stop().await;
                assert_eq!(
                    row(&t.db, id).await.dead,
                    expect_dead,
                    "max {max_attempts}, attempts {attempts}, lost {lost}"
                );
            }
        })
        .await;
    }

    fn panics(_ctx: JobContext, _payload: Value) -> HandlerFuture {
        Box::pin(async { panic!("handler panicked on purpose") })
    }

    fn panics_before_the_future(_ctx: JobContext, _payload: Value) -> HandlerFuture {
        panic!("handler panicked on purpose")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn panicking_handler_keeps_slot() {
        within("crash::panicking_handler_keeps_slot", async {
            let t = TestDb::new().await;
            let first = add(&t.db, "acc.panic", json!({}), 8).await;
            let second = add(&t.db, "acc.panic_early", json!({}), 8).await;
            let after = add(&t.db, "acc.after", json!({}), 8).await;
            let mut tasks = Tasks::new();
            tasks.worker(
                &t.db,
                vec![
                    handler("acc.panic", panics, 5),
                    handler("acc.panic_early", panics_before_the_future, 5),
                    handler("acc.after", ok, 5),
                ],
                Duration::from_secs(30),
            );
            // One slot: the last job runs only if the slot survived both panics.
            eventually("the slot still works", || async {
                row(&t.db, after).await.finished
            })
            .await;
            tasks.stop().await;
            for id in [first, second] {
                let r = row(&t.db, id).await;
                // The back-off starts at 0 s, so a second attempt can already have run.
                assert!(r.attempts >= 1 && r.lost_runs == 0, "{r:?}");
                assert!(!r.finished && r.locked_by.is_none(), "{r:?}");
                assert!(r.last_error.unwrap_or_default().contains("panic"));
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reported_failures_are_not_crashes() {
        within("crash::reported_failures_are_not_crashes", async {
            let t = TestDb::new().await;
            let id = add(&t.db, "acc.fail", json!({}), 8).await;
            let mut tasks = Tasks::new();
            tasks.worker(
                &t.db,
                vec![handler("acc.fail", fail, 5)],
                Duration::from_secs(30),
            );
            // No waiting for the back-off, and no guess when a random retry comes.
            for attempt in 1..=8 {
                eventually("the next attempt is reported", || async {
                    exec(
                        &t.db,
                        "update platform.jobs set run_at = now() where finished_at is null",
                    )
                    .await;
                    let r = row(&t.db, id).await;
                    r.dead || r.attempts > attempt
                })
                .await;
            }
            tasks.stop().await;
            // A dead job never runs again: 8 attempts mean that it died at the 8th, not before.
            let r = row(&t.db, id).await;
            assert_eq!((r.attempts, r.lost_runs), (8, 0), "{r:?}");
            assert_eq!(r.last_error.as_deref(), Some("reported failure"));
        })
        .await;
    }
}

mod events {
    use super::*;
    use kernel::{ErrorCode, Event};
    use platform::{ModuleDef, Registry, SubscriptionDef, emit, emit_with_id};
    use utoipa::openapi::{Info, OpenApi, Paths};

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Sample {
        id: u32,
    }

    impl Event for Sample {
        const KIND: &'static str = "acc.sample.v1";
    }

    static JOBS: [JobHandlerDef; 1] = [JobHandlerDef {
        kind: "acc.on_sample",
        handler: ok,
        timeout: Duration::from_secs(5),
    }];
    static SUBSCRIPTIONS: [SubscriptionDef; 1] = [SubscriptionDef {
        event_kind: "acc.sample.v1",
        handler_kind: "acc.on_sample",
    }];
    static ERRORS: [ErrorCode; 0] = [];

    fn openapi() -> OpenApi {
        OpenApi::new(Info::new("acc", "1.0.0"), Paths::new())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn jobs_retry_for_a_day() {
        let t = TestDb::new().await;
        let registry = Registry::build(&[ModuleDef {
            name: "acc",
            routes: |router| router,
            openapi,
            jobs: &JOBS,
            subscriptions: &SUBSCRIPTIONS,
            schedules: &[],
            error_codes: &ERRORS,
            background: &[],
        }])
        .expect("valid registry");
        let clock = FixedClock::new(ts(T0));
        let mut conn = t.db.pool().acquire().await.unwrap();
        emit(&mut conn, &registry, &clock, &Sample { id: 1 })
            .await
            .unwrap();
        let id = uuid::Uuid::now_v7();
        emit_with_id(&mut conn, &registry, &clock, id, &Sample { id: 2 })
            .await
            .unwrap();
        drop(conn);
        let limits: Vec<i32> = sqlx::query_scalar("select max_attempts from platform.jobs")
            .fetch_all(t.db.pool())
            .await
            .unwrap();
        assert_eq!(limits, vec![60, 60]);
        assert_eq!(NewJob::default().max_attempts, 8);
        // Full jitter waits half the cap on average: together about 25.7 hours.
        let mean: Duration = (1..60).map(|a| platform::jobs::backoff_cap(a) / 2).sum();
        assert!(mean > Duration::from_secs(24 * 3600), "{mean:?}");
    }
}
