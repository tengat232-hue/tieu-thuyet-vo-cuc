//! Acceptance test for ID-02: the worker gives its handlers the registry, so that a job such
//! as the final deletion can send events.
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not change this file.
//! CI installs it from `acceptance/packs/ID-02/`.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`. A missing variable fails the test.
#![allow(clippy::pedantic)]

use std::sync::Arc;
use std::time::Duration;

use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob, WorkerOptions};
use platform::jobs::{enqueue, run_worker_with_registry};
use platform::testing::TestDb;
use platform::{ModuleDef, Ports, Registry};
use tokio_util::sync::CancellationToken;

const KIND: &str = "id02.look";

/// The registry of the handler is the one of the worker: it knows this very job.
async fn look(ctx: JobContext) -> Result<(), JobError> {
    let jobs = ctx.registry.job_handlers();
    if jobs.iter().any(|job| job.kind == KIND) {
        return Ok(());
    }
    Err(JobError::Permanent(anyhow::anyhow!("an empty registry")))
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: KIND,
    handler: |ctx, _| Box::pin(look(ctx)),
    timeout: Duration::from_secs(5),
}];

#[tokio::test]
async fn handlers_get_the_registry() {
    let t = TestDb::new().await;
    let module = ModuleDef {
        name: "id02",
        routes: |router| router,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    };
    let registry = Arc::new(Registry::build(&[module]).expect("a registry"));
    let mut conn = t.db.acquire().await.expect("a connection");
    let job = NewJob {
        kind: KIND,
        ..NewJob::default()
    };
    enqueue(&mut conn, job).await.expect("a job");

    let stop = CancellationToken::new();
    let options = WorkerOptions {
        poll_interval: Duration::from_millis(20),
        ..WorkerOptions::default()
    };
    let ports = Arc::new(Ports::default());
    let work = run_worker_with_registry(t.db.clone(), ports, registry, options, stop.clone());
    let worker = tokio::spawn(work);
    let mut seen: (bool, Option<String>) = (false, None);
    for _ in 0..500 {
        seen = sqlx::query_as(
            "select finished_at is not null, last_error from platform.jobs where kind = $1",
        )
        .bind(KIND)
        .fetch_one(&mut *conn)
        .await
        .expect("the job");
        if seen != (false, None) {
            break;
        }
        // pack-lint: allow-sleep the row of the job is the readiness check, asked for 10 s
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stop.cancel();
    worker.await.expect("the worker ends");
    assert_eq!(seen, (true, None), "the job has run without an error");
}
