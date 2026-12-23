//! Coder's own tests (M0-05a): fencing and panic cases the pack does not cover.
#![cfg(feature = "testing")]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use kernel::{Clock, FixedClock, SystemClock};
use platform::Db;
use platform::jobs::{
    JobContext, JobError, JobHandlerDef, NewJob, ScheduleDef, WorkerOptions, enqueue,
    run_scheduler, run_worker,
};
use platform::testing::TestDb;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

type HandlerFuture = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;
type State = (i32, Option<String>, bool, bool, Option<String>);

async fn add(db: &Db, kind: &'static str, payload: Value) -> i64 {
    let mut conn = db.pool().acquire().await.expect("connection");
    let job = NewJob {
        kind,
        payload,
        ..NewJob::default()
    };
    enqueue(&mut conn, job)
        .await
        .expect("enqueue")
        .expect("no dedupe key, so always enqueued")
}

async fn state(db: &Db, id: i64) -> State {
    sqlx::query_as(
        "select attempts, locked_by, finished_at is not null, dead_at is not null, last_error
         from platform.jobs where id = $1",
    )
    .bind(id)
    .fetch_one(db.pool())
    .await
    .expect("job row")
}

/// Runs a one-slot worker until job `last` is finished.
async fn work_until_finished(db: &Db, handlers: Vec<JobHandlerDef>, last: i64) {
    let shutdown = CancellationToken::new();
    let opts = WorkerOptions {
        concurrency: 1,
        poll_interval: Duration::from_millis(10),
        lock_for: Duration::from_secs(30),
    };
    let worker = tokio::spawn(run_worker(db.clone(), handlers, opts, shutdown.clone()));
    let finished = tokio::time::timeout(Duration::from_secs(15), async {
        while !state(db, last).await.2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    shutdown.cancel();
    worker.await.expect("the worker does not panic");
    finished.expect("the slot reached the last job");
}

fn def(kind: &'static str, handler: platform::jobs::HandlerFn, timeout_ms: u64) -> JobHandlerDef {
    JobHandlerDef {
        kind,
        handler,
        timeout: Duration::from_millis(timeout_ms),
    }
}

fn ok(_ctx: JobContext, _payload: Value) -> HandlerFuture {
    Box::pin(async { Ok(()) })
}

/// While it runs, somebody else changes its row with the SQL in the payload.
fn overtaken(ctx: JobContext, payload: Value) -> HandlerFuture {
    Box::pin(async move {
        let sql = payload["sql"].as_str().expect("sql").to_owned();
        sqlx::query(&sql)
            .bind(ctx.job_id)
            .execute(ctx.db.pool())
            .await
            .expect("row changed");
        if payload["fail"] == true {
            return Err(JobError::Permanent(anyhow::anyhow!("late failure")));
        }
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn result_needs_the_same_worker_and_an_unfinished_row() {
    let t = TestDb::new().await;
    for fail in [false, true] {
        // The attempt number alone is not enough.
        let other_worker = add(
            &t.db,
            "own.overtaken",
            serde_json::json!({
                "fail": fail,
                "sql": "update platform.jobs set locked_by = 'other' where id = $1",
            }),
        )
        .await;
        // Closed by hand, with the lock columns left as they were.
        let closed = add(
            &t.db,
            "own.overtaken",
            serde_json::json!({
                "fail": fail,
                "sql": "update platform.jobs set finished_at = now(), last_error = 'by hand'
                        where id = $1",
            }),
        )
        .await;
        let last = add(&t.db, "own.ok", Value::Null).await;
        let handlers = vec![
            def("own.overtaken", overtaken, 5_000),
            def("own.ok", ok, 5_000),
        ];
        work_until_finished(&t.db, handlers, last).await;

        let row = state(&t.db, other_worker).await;
        assert_eq!(row, (1, Some("other".to_owned()), false, false, None));
        let (attempts, locked_by, finished, dead, error) = state(&t.db, closed).await;
        assert_eq!((attempts, finished, dead), (1, true, false));
        assert!(
            locked_by.is_some(),
            "nothing was changed, not even the lock"
        );
        assert_eq!(error.as_deref(), Some("by hand"));
    }
}

struct PanicsOnDrop;

impl Drop for PanicsOnDrop {
    fn drop(&mut self) {
        panic!("dropped on purpose");
    }
}

/// Never ends; its future panics when the timeout cancels it.
fn panics_when_cancelled(_ctx: JobContext, _payload: Value) -> HandlerFuture {
    Box::pin(async {
        let _guard = PanicsOnDrop;
        std::future::pending::<()>().await;
        Ok(())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn panic_while_cancelling_keeps_slot() {
    let t = TestDb::new().await;
    let id = add(&t.db, "own.cancelled", Value::Null).await;
    let last = add(&t.db, "own.ok", Value::Null).await;
    let handlers = vec![
        def("own.cancelled", panics_when_cancelled, 50),
        def("own.ok", ok, 5_000),
    ];
    work_until_finished(&t.db, handlers, last).await;
    let (attempts, locked_by, finished, _, error) = state(&t.db, id).await;
    assert_eq!((attempts, locked_by, finished), (1, None, false));
    let error = error.expect("last_error");
    assert!(
        error.contains("panic") && error.contains("dropped on purpose"),
        "{error}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dedupe_key_names_schedule_and_slot() {
    let t = TestDb::new().await;
    let now = SystemClock.now();
    let day = now.as_offset().unix_timestamp() / 86_400;
    let schedule = ScheduleDef {
        kind: "own.daily",
        every: Some(Duration::from_hours(24)),
        cron_utc: None,
    };
    let shutdown = CancellationToken::new();
    let scheduler = tokio::spawn(run_scheduler(
        t.db.clone(),
        vec![schedule],
        Arc::new(FixedClock::new(now)),
        shutdown.clone(),
    ));
    let key = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let key: Option<String> = sqlx::query_scalar("select dedupe_key from platform.jobs")
                .fetch_optional(t.db.pool())
                .await
                .expect("query");
            if let Some(key) = key {
                break key;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the job is enqueued");
    shutdown.cancel();
    scheduler.await.expect("the scheduler does not panic");
    assert_eq!(key, format!("own.daily:every:86400:{day}"));
}
