//! Acceptance tests for PL-01 (job lanes and merged jobs).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::hash_map::RandomState;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use kernel::Timestamp;
use platform::Db;
use platform::jobs::{
    HandlerFn, JobContext, JobError, JobHandlerDef, LANES, Lane, NewJob, WorkerOptions, enqueue,
    enqueue_merged, run_worker,
};
use platform::testing::TestDb;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

type HandlerFuture = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'static>>;

const URGENT: &str = "catalog.revalidate_pages";
const HEAVY: &str = "media.process";

async fn within<F: Future<Output = ()>>(name: &str, fut: F) {
    tokio::time::timeout(Duration::from_secs(90), fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out"));
}

async fn eventually<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(30);
    while !check().await {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Stops the worker even when an assertion panics. Declare after `TestDb`.
struct Worker {
    shutdown: CancellationToken,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn start(db: &Db, concurrency: usize, handlers: &[(&'static str, HandlerFn)]) -> Self {
        let defs = handlers
            .iter()
            .map(|&(kind, handler)| JobHandlerDef {
                kind,
                handler,
                timeout: Duration::from_secs(60),
            })
            .collect();
        let opts = WorkerOptions {
            concurrency,
            poll_interval: Duration::from_millis(20),
            lock_for: Duration::from_secs(120),
        };
        let shutdown = CancellationToken::new();
        let handle = tokio::spawn(run_worker(db.clone(), defs, opts, shutdown.clone()));
        Self {
            shutdown,
            handle: Some(handle),
        }
    }

    async fn stop(mut self) {
        self.shutdown.cancel();
        let handle = self.handle.take().expect("stopped once");
        tokio::time::timeout(Duration::from_secs(20), handle)
            .await
            .expect("the worker stops promptly")
            .expect("the worker does not panic");
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown.cancel();
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

async fn exec(db: &Db, sql: &str) {
    sqlx::query(sql).execute(db.pool()).await.unwrap();
}

async fn int(db: &Db, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db.pool()).await.unwrap()
}

async fn add(db: &Db, kind: &'static str) {
    let mut conn = db.pool().acquire().await.unwrap();
    let job = NewJob {
        kind,
        ..NewJob::default()
    };
    enqueue(&mut conn, job).await.unwrap().expect("enqueued");
}

/// The database clock, moved by some seconds: `run_at` is compared with it.
async fn db_time(db: &Db, plus_secs: i32) -> Timestamp {
    let text: String = sqlx::query_scalar(
        "select to_char((now() + make_interval(secs => $1)) at time zone 'utc',
                        'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
    )
    .bind(f64::from(plus_secs))
    .fetch_one(db.pool())
    .await
    .unwrap();
    serde_json::from_value(Value::String(text)).expect("valid timestamp")
}

/// A new random number in `0..below` on every call.
fn random(below: u64) -> u64 {
    RandomState::new().build_hasher().finish() % below
}

fn ok(_ctx: JobContext, _payload: Value) -> HandlerFuture {
    Box::pin(async { Ok(()) })
}

mod lanes {
    use super::*;

    static NORMAL_STARTED: AtomicUsize = AtomicUsize::new(0);
    static NORMAL_GATE: Semaphore = Semaphore::const_new(0);
    static URGENT_RUNS: AtomicUsize = AtomicUsize::new(0);

    /// Holds its slot until the test lets it go.
    fn stuck(_ctx: JobContext, _payload: Value) -> HandlerFuture {
        Box::pin(async {
            NORMAL_STARTED.fetch_add(1, Ordering::SeqCst);
            NORMAL_GATE.acquire().await.unwrap().forget();
            Ok(())
        })
    }

    fn urgent(_ctx: JobContext, _payload: Value) -> HandlerFuture {
        Box::pin(async {
            URGENT_RUNS.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn urgent_starts_with_100k_waiting() {
        within("urgent_starts_with_100k_waiting", async {
            assert!(LANES.contains(&(URGENT, Lane::Urgent)), "{URGENT}");
            let t = TestDb::new().await;
            exec(
                &t.db,
                "insert into platform.jobs (kind, run_at)
                 select 'test.stuck', now() - interval '1 hour' from generate_series(1, 100000)",
            )
            .await;
            exec(&t.db, "analyze platform.jobs").await;
            let worker = Worker::start(&t.db, 4, &[("test.stuck", stuck), (URGENT, urgent)]);
            eventually("normal jobs hold every slot they may use", || async {
                NORMAL_STARTED.load(Ordering::SeqCst) >= 3
            })
            .await;

            // Every slot for normal jobs is stuck, and 99,997 older jobs wait.
            for round in 1..=5 {
                let asked = Instant::now();
                add(&t.db, URGENT).await;
                eventually("the urgent job runs", || async {
                    URGENT_RUNS.load(Ordering::SeqCst) >= round
                })
                .await;
                let waited = asked.elapsed();
                assert!(waited < Duration::from_secs(2), "waited {waited:?}");
            }
            assert_eq!(
                NORMAL_STARTED.load(Ordering::SeqCst),
                3,
                "one of 4 slots takes only urgent jobs, the other 3 also take normal ones"
            );

            // Urgent jobs do not stop the normal ones.
            for _ in 0..200 {
                add(&t.db, URGENT).await;
            }
            NORMAL_GATE.add_permits(100);
            eventually("normal jobs go on under urgent load", || async {
                NORMAL_STARTED.load(Ordering::SeqCst) >= 100
            })
            .await;
            NORMAL_GATE.add_permits(1_000_000);
            worker.stop().await;
        })
        .await;
    }

    static HEAVY_NOW: AtomicUsize = AtomicUsize::new(0);
    static HEAVY_MOST: AtomicUsize = AtomicUsize::new(0);

    fn heavy(_ctx: JobContext, _payload: Value) -> HandlerFuture {
        Box::pin(async {
            let now = HEAVY_NOW.fetch_add(1, Ordering::SeqCst) + 1;
            HEAVY_MOST.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(40)).await;
            HEAVY_NOW.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn heavy_at_most_one() {
        within("heavy_at_most_one", async {
            assert!(LANES.contains(&(HEAVY, Lane::Heavy)), "{HEAVY}");
            // A small worker has no slot to reserve: it must still run every lane.
            for concurrency in [1, 2, 4] {
                let t = TestDb::new().await;
                for _ in 0..8 {
                    add(&t.db, HEAVY).await;
                    add(&t.db, "test.ok").await;
                    add(&t.db, URGENT).await;
                }
                let handlers: [(&str, HandlerFn); 3] =
                    [(HEAVY, heavy), ("test.ok", ok), (URGENT, ok)];
                let worker = Worker::start(&t.db, concurrency, &handlers);
                eventually("all three lanes are empty", || async {
                    int(
                        &t.db,
                        "select count(*) from platform.jobs
                         where finished_at is not null and dead_at is null",
                    )
                    .await
                        == 24
                })
                .await;
                worker.stop().await;
                assert_eq!(
                    HEAVY_MOST.load(Ordering::SeqCst),
                    1,
                    "heavy jobs at the same time with {concurrency} slots"
                );
            }
        })
        .await;
    }
}

mod coalesce {
    use super::*;

    /// `source` is what changes; `copy` is what the job brings up to date.
    async fn tables(db: &Db) {
        exec(
            db,
            "create table public.source (key text primary key, version bigint not null)",
        )
        .await;
        exec(
            db,
            "create table public.copy (key text primary key, version bigint not null,
                                       runs bigint not null default 1)",
        )
        .await;
    }

    async fn refresh_with_pause(ctx: JobContext, payload: Value, pause: u64) {
        let key = payload["key"].as_str().expect("the payload names the key");
        let version: i64 = sqlx::query_scalar("select version from public.source where key = $1")
            .bind(key)
            .fetch_one(ctx.db.pool())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(pause)).await;
        sqlx::query(
            "insert into public.copy (key, version) values ($1, $2)
             on conflict (key) do update set version = excluded.version, runs = copy.runs + 1",
        )
        .bind(key)
        .bind(version)
        .execute(ctx.db.pool())
        .await
        .unwrap();
    }

    fn refresh(ctx: JobContext, payload: Value) -> HandlerFuture {
        Box::pin(async move {
            refresh_with_pause(ctx, payload, random(15)).await;
            Ok(())
        })
    }

    /// One change and its request in one transaction that stays open for a while.
    async fn change(db: &Db, key: &str, run_at: Timestamp, open_for: Duration) {
        let mut tx = db.pool().begin().await.unwrap();
        sqlx::query(
            "insert into public.source (key, version) values ($1, 1)
             on conflict (key) do update set version = source.version + 1",
        )
        .bind(key)
        .execute(&mut *tx)
        .await
        .unwrap();
        enqueue_merged(&mut tx, "test.refresh", key, json!({ "key": key }), run_at)
            .await
            .unwrap();
        tokio::time::sleep(open_for).await;
        tx.commit().await.unwrap();
    }

    const OPEN_JOBS: &str = "select count(*) from platform.jobs where finished_at is null";

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn random_interleavings_lose_nothing() {
        within("random_interleavings_lose_nothing", async {
            const KEYS: u64 = 3;
            const WRITERS: usize = 3;
            const CHANGES: usize = 80;
            let t = TestDb::new().await;
            tables(&t.db).await;
            let worker = Worker::start(&t.db, 4, &[("test.refresh", refresh)]);
            let writers: Vec<_> = (0..WRITERS)
                .map(|_| {
                    let db = t.db.clone();
                    tokio::spawn(async move {
                        for _ in 0..CHANGES {
                            let key = format!("k{}", random(KEYS));
                            let now = db_time(&db, 0).await;
                            change(&db, &key, now, Duration::from_millis(random(6))).await;
                        }
                    })
                })
                .collect();
            for writer in writers {
                writer.await.expect("no request fails");
            }
            eventually("the queue is empty", || async {
                int(&t.db, OPEN_JOBS).await == 0
            })
            .await;
            worker.stop().await;

            let stale: Vec<(String, i64, Option<i64>)> = sqlx::query_as(
                "select key, source.version, copy.version
                 from public.source left join public.copy using (key)
                 where copy.version is distinct from source.version",
            )
            .fetch_all(t.db.pool())
            .await
            .unwrap();
            assert!(stale.is_empty(), "missed the newest change: {stale:?}");
            let changes = i64::try_from(WRITERS * CHANGES).unwrap();
            assert_eq!(
                int(
                    &t.db,
                    "select sum(version)::bigint from public.source"
                )
                .await,
                changes
            );
            let runs = int(&t.db, "select sum(runs)::bigint from public.copy").await;
            assert!(runs < changes, "{runs} runs for {changes} requests: nothing was merged");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn uncommitted_request_is_not_missed() {
        within("uncommitted_request_is_not_missed", async {
            let t = TestDb::new().await;
            tables(&t.db).await;
            let now = db_time(&t.db, 0).await;
            change(&t.db, "k", now, Duration::ZERO).await;

            // A second request joins the waiting job, and its transaction is still open.
            let mut tx = t.db.pool().begin().await.unwrap();
            sqlx::query("update public.source set version = 2 where key = 'k'")
                .execute(&mut *tx)
                .await
                .unwrap();
            enqueue_merged(&mut tx, "test.refresh", "k", json!({ "key": "k" }), now)
                .await
                .unwrap();
            let worker = Worker::start(&t.db, 1, &[("test.refresh", refresh), ("test.ok", ok)]);
            // The only slot takes the oldest job it can get: when this newer one is done,
            // it has passed the locked one.
            add(&t.db, "test.ok").await;
            eventually("the worker passed the locked job", || async {
                int(
                    &t.db,
                    "select count(*) from platform.jobs
                     where kind = 'test.ok' and finished_at is not null",
                )
                .await
                    == 1
            })
            .await;
            assert_eq!(
                int(&t.db, "select count(*) from public.copy").await,
                0,
                "a run before the commit would copy the old version"
            );
            tx.commit().await.unwrap();
            eventually("the queue is empty", || async {
                int(&t.db, OPEN_JOBS).await == 0
            })
            .await;
            assert_eq!(int(&t.db, "select version from public.copy").await, 2);
            assert_eq!(int(&t.db, "select runs from public.copy").await, 1);
            worker.stop().await;

            // A request moves a waiting job forward, never back, and never adds a second row.
            let seconds_left = "select extract(epoch from run_at - now())::bigint
                                from platform.jobs where finished_at is null";
            for (asked, want) in [(3600, 3600), (7200, 3600), (600, 600), (1800, 600)] {
                let at = db_time(&t.db, asked).await;
                change(&t.db, "k", at, Duration::ZERO).await;
                let left = int(&t.db, seconds_left).await;
                assert!((want - 60..=want).contains(&left), "{asked}: {left}");
                assert_eq!(int(&t.db, OPEN_JOBS).await, 1);
            }
            // The same key of another kind is another job.
            let mut conn = t.db.pool().acquire().await.unwrap();
            let at = db_time(&t.db, 600).await;
            enqueue_merged(&mut conn, "test.other", "k", json!({}), at)
                .await
                .unwrap();
            drop(conn);
            assert_eq!(int(&t.db, OPEN_JOBS).await, 2);
        })
        .await;
    }

    const ROUNDS: usize = 12;
    static ROUND: AtomicUsize = AtomicUsize::new(0);
    static LAST_TOKEN: AtomicI64 = AtomicI64::new(0);
    static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// While it runs, a new request for its key arrives; every other run then fails for good.
    fn overtaken(ctx: JobContext, _payload: Value) -> HandlerFuture {
        Box::pin(async move {
            let round = ROUND.fetch_add(1, Ordering::SeqCst) + 1;
            let token: i64 =
                sqlx::query_scalar("select attempts::bigint from platform.jobs where id = $1")
                    .bind(ctx.job_id)
                    .fetch_one(ctx.db.pool())
                    .await
                    .unwrap();
            let before = LAST_TOKEN.swap(token, Ordering::SeqCst);
            let mut problems = Vec::new();
            if token <= before {
                problems.push(format!("run {round}: token {token} after {before}"));
            }
            if ctx.attempt != 1 {
                problems.push(format!("run {round}: attempt {} of a new run", ctx.attempt));
            }
            PROBLEMS.lock().unwrap().extend(problems);
            if round < ROUNDS {
                let now = db_time(&ctx.db, 0).await;
                let mut conn = ctx.db.pool().acquire().await.unwrap();
                enqueue_merged(&mut conn, "test.overtaken", "k", json!({}), now)
                    .await
                    .unwrap();
                if round % 2 == 0 {
                    return Err(JobError::Permanent(anyhow!("fails for good")));
                }
            }
            Ok(())
        })
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rerun_keeps_fencing() {
        within("rerun_keeps_fencing", async {
            let t = TestDb::new().await;
            let now = db_time(&t.db, 0).await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            enqueue_merged(&mut conn, "test.overtaken", "k", json!({}), now)
                .await
                .unwrap();
            drop(conn);
            let worker = Worker::start(&t.db, 4, &[("test.overtaken", overtaken)]);
            eventually("the job is finished", || async {
                int(&t.db, OPEN_JOBS).await == 0
            })
            .await;
            worker.stop().await;
            let problems = PROBLEMS.lock().unwrap().clone();
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(
                ROUND.load(Ordering::SeqCst),
                ROUNDS,
                "a request during a run means one more run, also when that run fails"
            );
            assert_eq!(int(&t.db, "select count(*) from platform.jobs").await, 1);
            assert_eq!(
                int(
                    &t.db,
                    "select count(*) from platform.jobs where dead_at is not null or run_again"
                )
                .await,
                0
            );
        })
        .await;
    }
}
