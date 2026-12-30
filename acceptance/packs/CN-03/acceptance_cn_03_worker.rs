//! Acceptance tests for CN-03 in `platform`: a job can ask who listens to an event.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

mod worker {
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use platform::jobs::{
        JobContext, JobError, JobHandlerDef, WorkerOptions, run_worker_with_ports,
        run_worker_with_registry,
    };
    use platform::testing::TestDb;
    use platform::{ModuleDef, Ports, Registry, SubscriptionDef};
    use serde_json::Value;
    use tokio::task::JoinHandle;
    use tokio_util::sync::CancellationToken;

    const EVENT: &str = "media.processed.v1";
    const KIND: &str = "cn03.ask";
    /// How many listeners each run has seen.
    static SEEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    type Work = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;

    fn ask(job: JobContext, _: Value) -> Work {
        Box::pin(async move {
            let listeners = job.registry.subscribers(EVENT).len();
            SEEN.lock().unwrap().push(listeners);
            Ok(())
        })
    }

    const MODULE: ModuleDef = ModuleDef {
        name: "cn03",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[JobHandlerDef {
            kind: KIND,
            handler: ask,
            timeout: Duration::from_secs(5),
        }],
        subscriptions: &[SubscriptionDef {
            event_kind: EVENT,
            handler_kind: KIND,
        }],
        schedules: &[],
        error_codes: &[],
        background: &[],
    };

    /// Queues one job and waits until the worker has done it.
    async fn once(db: &TestDb, worker: JoinHandle<()>, stop: CancellationToken) {
        sqlx::query("insert into platform.jobs (kind, payload) values ($1, '{}')")
            .bind(KIND)
            .execute(db.db.pool())
            .await
            .expect("queue");
        let done = async {
            // pack-lint: allow-sleep asks the database until the job is done
            loop {
                let open: i64 = sqlx::query_scalar(
                    "select count(*) from platform.jobs where finished_at is null",
                )
                .fetch_one(db.db.pool())
                .await
                .expect("count");
                if open == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            stop.cancel();
            worker.await.expect("the worker");
        };
        let done = tokio::time::timeout(Duration::from_secs(20), done).await;
        done.expect("the job is done within 20 s");
    }

    #[tokio::test]
    async fn job_gets_the_registry() {
        let db = TestDb::new().await;
        let registry = Arc::new(Registry::build(&[MODULE]).expect("a registry"));
        let ports = Arc::new(Ports::default());
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(20),
            lock_for: Duration::from_secs(60),
        };
        let stop = CancellationToken::new();
        let worker = tokio::spawn(run_worker_with_registry(
            db.db.clone(),
            ports.clone(),
            registry.clone(),
            options,
            stop.clone(),
        ));
        once(&db, worker, stop).await;
        assert_eq!(*SEEN.lock().unwrap(), [1], "the subscriber of the registry");

        // The older way is still there. It knows only handlers, so nobody listens.
        let stop = CancellationToken::new();
        let worker = tokio::spawn(run_worker_with_ports(
            db.db.clone(),
            ports,
            registry.job_handlers(),
            options,
            stop.clone(),
        ));
        once(&db, worker, stop).await;
        assert_eq!(*SEEN.lock().unwrap(), [1, 0], "an empty registry");
    }
}
