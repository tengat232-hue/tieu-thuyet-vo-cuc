//! A failed job names its whole cause, in the log and in `last_error`; an outage
//! of the database is one line, not one for each look at the queue.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use kernel::{AppError, Clock, FixedClock, Timestamp};
use platform::Db;
use platform::jobs::{
    HandlerFn, JobContext, JobError, JobHandlerDef, NewJob, ScheduleDef, WorkerOptions, enqueue,
    enqueue_merged, run_scheduler, run_worker,
};
use platform::testing::TestDb;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::common::{Gate, Lines, Proxy, listen, password, until};

type Run = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;

/// In every payload and in one row: neither may reach a log line.
const PRIVATE: &str = "bi-mat-4711";

/// A real error of the database. Its `Debug` form prints the row.
fn breaks_a_rule(ctx: JobContext, _payload: Value) -> Run {
    Box::pin(async move {
        sqlx::query("insert into public.op02 (word) values ($1)")
            .bind(PRIVATE)
            .execute(ctx.db.pool())
            .await
            .map_err(|e| AppError::internal(anyhow::Error::from(e).context("khong-ghi-duoc")))?;
        Ok(())
    })
}

fn gives_up(_ctx: JobContext, _payload: Value) -> Run {
    Box::pin(async {
        Err(JobError::Permanent(
            anyhow::anyhow!("het-cach").context("bo-cuoc"),
        ))
    })
}

fn panics(_ctx: JobContext, _payload: Value) -> Run {
    Box::pin(async { panic!("vo-tran") })
}

fn never_ends(_ctx: JobContext, _payload: Value) -> Run {
    Box::pin(std::future::pending())
}

fn succeeds(_ctx: JobContext, _payload: Value) -> Run {
    Box::pin(async { Ok(()) })
}

/// Another worker has taken the job over; then this run fails.
fn loses_the_job(ctx: JobContext, _payload: Value) -> Run {
    Box::pin(async move {
        sqlx::query(
            "update platform.jobs set attempts = attempts + 1, locked_by = 'other',
                    locked_until = now() + interval '1 hour' where id = $1",
        )
        .bind(ctx.job_id)
        .execute(ctx.db.pool())
        .await
        .unwrap();
        Err(JobError::Permanent(anyhow::anyhow!("muon-roi")))
    })
}

/// A new request arrives during a run that then fails for good.
fn is_asked_again(ctx: JobContext, payload: Value) -> Run {
    Box::pin(async move {
        if payload["again"] != true {
            return Ok(()); // the new run
        }
        let mut conn = ctx.db.pool().acquire().await.unwrap();
        enqueue_merged(&mut conn, "op02.again", "k", json!({}), Timestamp::now())
            .await
            .unwrap();
        Err(JobError::Permanent(anyhow::anyhow!("lan-nay-hong")))
    })
}

fn def(kind: &'static str, handler: HandlerFn, timeout_ms: u64) -> JobHandlerDef {
    JobHandlerDef {
        kind,
        handler,
        timeout: Duration::from_millis(timeout_ms),
    }
}

fn handlers() -> Vec<JobHandlerDef> {
    vec![
        def("op02.rule", breaks_a_rule, 5_000),
        def("op02.permanent", gives_up, 5_000),
        def("op02.panic", panics, 5_000),
        def("op02.timeout", never_ends, 50),
        def("op02.good", succeeds, 5_000),
        def("op02.lost", loses_the_job, 5_000),
        def("op02.again", is_asked_again, 5_000),
    ]
}

fn options(concurrency: usize) -> WorkerOptions {
    WorkerOptions {
        concurrency,
        poll_interval: Duration::from_millis(20),
        ..WorkerOptions::default()
    }
}

/// Runs a worker until `done`, and waits for its end, so every line is written.
async fn work_until(db: &Db, what: &str, done: impl AsyncFnMut() -> bool) {
    let stop = CancellationToken::new();
    let worker = tokio::spawn(run_worker(db.clone(), handlers(), options(1), stop.clone()));
    until(what, done).await;
    stop.cancel();
    worker.await.unwrap();
}

async fn job(db: &Db, kind: &'static str, max_attempts: u16) -> i64 {
    let mut conn = db.pool().acquire().await.unwrap();
    let job = NewJob {
        kind,
        payload: json!({ "word": PRIVATE }),
        max_attempts,
        ..NewJob::default()
    };
    enqueue(&mut conn, job).await.unwrap().expect("a new job")
}

async fn last_error(db: &Db, id: i64) -> Option<String> {
    sqlx::query_scalar("select last_error from platform.jobs where id = $1")
        .bind(id)
        .fetch_one(db.pool())
        .await
        .unwrap()
}

async fn yes(db: &Db, question: &str) -> bool {
    sqlx::query_scalar(question)
        .fetch_one(db.pool())
        .await
        .unwrap()
}

/// The WARN and ERROR lines about one job, as (level, line).
fn about(lines: &Lines, id: i64) -> Vec<(String, Value)> {
    lines
        .json()
        .into_iter()
        .filter(|line| line["job_id"] == id)
        .map(|line| (line["level"].as_str().unwrap().to_owned(), line))
        .collect()
}

#[tokio::test]
async fn a_failed_run_keeps_the_error_of_the_database() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    for sql in [
        "create table public.op02 (word text constraint moi_tu_mot_lan unique)",
        "insert into public.op02 values ('bi-mat-4711')",
    ] {
        sqlx::query(sql).execute(test.db.pool()).await.unwrap();
    }
    let retried = job(&test.db, "op02.rule", 3).await;
    let dead = job(&test.db, "op02.rule", 1).await;
    let good = job(&test.db, "op02.good", 1).await;
    work_until(&test.db, "both failed, one good", async || {
        yes(
            &test.db,
            "select count(*) = 2 and (select count(*) = 1 from platform.jobs
                                      where finished_at is not null and dead_at is null)
             from platform.jobs where last_error is not null",
        )
        .await
    })
    .await;

    for (id, level) in [(retried, "WARN"), (dead, "ERROR")] {
        // The second run of the job that is tried again may have come already.
        let mut found = about(&lines, id);
        found.retain(|(_, line)| line["attempt"] == 1);
        assert_eq!(found.len(), 1, "one line for each failed run: {found:?}");
        let (got, line) = &found[0];
        assert_eq!(got, level);
        assert_eq!(line["kind"], "op02.rule");
        let cause = line["error"].as_str().expect("the cause");
        for part in ["khong-ghi-duoc", "duplicate key", "moi_tu_mot_lan"] {
            assert!(cause.contains(part), "{part} is missing: {cause}");
        }
        assert_eq!(last_error(&test.db, id).await.as_deref(), Some(cause));
    }
    assert!(about(&lines, good).is_empty());
    assert!(!lines.text().contains(PRIVATE), "a value is in the log");
}

#[tokio::test]
async fn a_dead_job_is_exactly_one_error() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let mut want = Vec::new();
    for (kind, cause) in [
        ("op02.permanent", "bo-cuoc: het-cach"),
        ("op02.panic", "vo-tran"),
        ("op02.timeout", "timed out"),
        ("op02.nobody", "op02.nobody"),
    ] {
        want.push((job(&test.db, kind, 1).await, kind, cause));
    }
    // Five workers disappeared with this one.
    let lost = job(&test.db, "op02.good", 8).await;
    sqlx::query("update platform.jobs set lost_runs = 5 where id = $1")
        .bind(lost)
        .execute(test.db.pool())
        .await
        .unwrap();
    want.push((lost, "op02.good", "worker lost"));

    work_until(&test.db, "five dead jobs", async || {
        yes(
            &test.db,
            "select count(*) = 5 from platform.jobs where dead_at is not null",
        )
        .await
    })
    .await;
    for (id, kind, cause) in want {
        let found = about(&lines, id);
        assert_eq!(found.len(), 1, "{kind}: {found:?}");
        let (level, line) = &found[0];
        assert_eq!((level.as_str(), &line["kind"]), ("ERROR", &json!(kind)));
        assert_eq!(line["attempt"], 1);
        let text = line["error"].as_str().unwrap();
        assert!(text.contains(cause), "{kind}: {text}");
        assert_eq!(last_error(&test.db, id).await.as_deref(), Some(text));
    }
    assert!(!lines.text().contains(PRIVATE), "a payload is in the log");
}

#[tokio::test]
async fn a_job_that_lives_on_is_no_error() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let lost = job(&test.db, "op02.lost", 1).await;
    {
        let mut conn = test.db.pool().acquire().await.unwrap();
        let again = json!({ "again": true });
        enqueue_merged(&mut conn, "op02.again", "k", again, Timestamp::now())
            .await
            .unwrap();
    }
    let good = job(&test.db, "op02.good", 1).await;
    work_until(&test.db, "all three ran", async || {
        yes(
            &test.db,
            "select (select last_error is not null from platform.jobs where kind = 'op02.again')
                and (select coalesce(locked_by, '') = 'other' from platform.jobs where kind = 'op02.lost')
                and (select finished_at is not null from platform.jobs where kind = 'op02.good')",
        )
        .await
    })
    .await;

    // The result belonged to another worker: its cause is nobody's business.
    assert!(!lines.text().contains("muon-roi"), "{}", lines.text());
    assert_eq!(last_error(&test.db, lost).await, None);
    assert!(about(&lines, good).is_empty());
    // The request during the run gives the job a new run: a warning, not an error.
    let again: i64 = sqlx::query_scalar("select id from platform.jobs where kind = 'op02.again'")
        .fetch_one(test.db.pool())
        .await
        .unwrap();
    let found = about(&lines, again);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "WARN");
    assert!(
        found[0].1["error"]
            .as_str()
            .unwrap()
            .contains("lan-nay-hong")
    );
    assert!(lines.json().iter().all(|line| line["level"] != "ERROR"));
}

#[test]
fn one_conversion_keeps_the_cause() {
    let nested = || anyhow::anyhow!("o-dia-day").context("khong-ghi-duoc");
    let refused = |status| AppError {
        code: "probe.refused",
        status,
        fields: None,
        source: Some(nested()),
    };
    let table = [
        (AppError::internal(nested()), true),
        (refused(503), true),
        (refused(429), true),
        (refused(499), false),
        (refused(404), false),
        (refused(422), false),
    ];
    for (error, again) in table {
        let (status, code) = (error.status, error.code);
        let (repeated, cause) = match JobError::from(error) {
            JobError::Retry(cause) => (true, cause),
            JobError::Permanent(cause) => (false, cause),
        };
        assert_eq!(repeated, again, "{status}");
        let text = format!("{cause:#}");
        for part in [code, "khong-ghi-duoc", "o-dia-day"] {
            assert!(text.contains(part), "{status}: {part} is missing: {text}");
        }
    }
}

#[tokio::test]
async fn an_outage_is_one_line_for_the_whole_worker() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let proxy = Proxy::start().await;
    let db = proxy.db(test.name(), 3).await;
    let stop = CancellationToken::new();
    let worker = tokio::spawn(run_worker(db, handlers(), options(3), stop.clone()));
    for outage in 1..=2 {
        // The worker works.
        let id = job(&test.db, "op02.good", 1).await;
        until("the job is done", async || {
            sqlx::query_scalar("select finished_at is not null from platform.jobs where id = $1")
                .bind(id)
                .fetch_one(test.db.pool())
                .await
                .unwrap()
        })
        .await;
        let back = lines.with("job claim works again");
        assert_eq!(back.len(), outage - 1, "{back:?}");
        assert_eq!(lines.with("job claim failed").len(), outage - 1);

        proxy.set(Gate::Shut);
        proxy.tried(12).await;
        let failed = lines.with("job claim failed");
        assert_eq!(failed.len(), outage, "one line, not one for each look");
        let line = failed.last().unwrap();
        assert_eq!(line["level"], "WARN");
        assert!(!line["error"].as_str().unwrap().is_empty(), "the reason");
        proxy.set(Gate::Open);
    }
    until("the second return", async || {
        lines.with("job claim works again").len() == 2
    })
    .await;
    stop.cancel();
    worker.await.unwrap();
    assert!(!lines.text().contains(&password()));
}

#[tokio::test]
async fn the_scheduler_writes_the_cause_and_no_row() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    for sql in [
        // A sequence counts also what is rolled back.
        "create sequence public.op02_tries",
        "create function public.op02_refuse() returns trigger language plpgsql as $$
         begin
           perform nextval('public.op02_tries');
           raise exception 'khong-xep-duoc-lich' using detail = 'hang bi-mat-4711';
         end $$",
        "create trigger op02_refuse before insert on platform.schedule_slots
         for each row execute function public.op02_refuse()",
    ] {
        sqlx::query(sql).execute(test.db.pool()).await.unwrap();
    }
    let now: Timestamp = serde_json::from_value(json!("2027-01-15T10:00:00Z")).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(now));
    let schedules = vec![ScheduleDef {
        kind: "op02.good",
        every: Some(Duration::from_secs(86_400)),
        cron_utc: None,
    }];
    let stop = CancellationToken::new();
    let scheduler = tokio::spawn(run_scheduler(
        test.db.clone(),
        schedules,
        clock,
        stop.clone(),
    ));
    until("three tries", async || {
        yes(&test.db, "select last_value >= 3 from public.op02_tries").await
    })
    .await;
    sqlx::query("drop trigger op02_refuse on platform.schedule_slots")
        .execute(test.db.pool())
        .await
        .unwrap();
    until("the job is there", async || {
        yes(
            &test.db,
            "select exists(select 1 from platform.jobs where kind = 'op02.good')",
        )
        .await
    })
    .await;
    stop.cancel();
    scheduler.await.unwrap();

    let failed = lines.with("scheduler: enqueue failed");
    assert_eq!(failed.len(), 1, "one line until it works again: {failed:?}");
    assert_eq!(failed[0]["kind"], "op02.good");
    let cause = failed[0]["error"].as_str().unwrap();
    assert!(cause.contains("khong-xep-duoc-lich"), "{cause}");
    assert!(!lines.text().contains(PRIVATE), "a row is in the log");
}
