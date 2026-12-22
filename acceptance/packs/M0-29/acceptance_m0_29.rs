//! Acceptance tests for M0-29 (platform: events fan-out, ModuleDef, AppState).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-29/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/platform/Cargo.toml` [dev-dependencies]:
//! `platform = { path = ".", features = ["testing"] }`, anyhow, axum, kernel,
//! serde (features: derive), serde_json, sqlx, tokio (features: macros,
//! rt-multi-thread, sync, time), tokio-util (features: rt), utoipa,
//! uuid (features: v7, serde).
#![allow(clippy::pedantic)]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use axum::Router;
use axum::routing::get;
use kernel::{AppError, ErrorCode, Event, FixedClock, Timestamp};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef, WorkerOptions, run_worker};
use platform::testing::TestDb;
use platform::{
    AppState, Config, Db, ModuleDef, Ports, Registry, SubscriptionDef, emit, emit_with_id, with_tx,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use utoipa::openapi::{Info, OpenApi, Paths};
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const FIXED_EVENT_ID: &str = "01948000-0000-7000-8000-000000000001";

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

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
                .expect("worker must stop promptly on shutdown")
                .expect("worker task must not panic");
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
            panic!(
                "timed out after {timeout:?} waiting for: {desc}; \
                 last state: {last_state}"
            );
        }
        let remaining = deadline - now;
        match tokio::time::timeout(remaining, cond()).await {
            Ok((true, _)) => return,
            Ok((false, state)) => {
                last_state = state;
            }
            Err(_) => {
                panic!(
                    "timed out after {timeout:?} waiting for: {desc} \
                     (poll hung); last state: {last_state}"
                );
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn ts(rfc3339: &str) -> Timestamp {
    serde_json::from_value(Value::String(rfc3339.to_owned())).expect("valid RFC3339 timestamp")
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn test_config() -> Config {
    let mut map = HashMap::new();
    map.insert(
        "VOCUC_DATABASE_URL".to_owned(),
        "postgres://app:pw@127.0.0.1:5432/vocuc".to_owned(),
    );
    map.insert(
        "VOCUC_PUBLIC_ORIGIN".to_owned(),
        "https://thuvienvocuc.example".to_owned(),
    );
    Config::from_map(&map).expect("valid test config")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleChapterPublished {
    story_id: Uuid,
    chapter_id: Uuid,
    number: u32,
    author_id: Uuid,
}

impl Event for SampleChapterPublished {
    const KIND: &'static str = "catalog.chapter_published.v1";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UnusedEvent {
    id: u32,
}

impl Event for UnusedEvent {
    const KIND: &'static str = "catalog.unused_event.v1";
}

fn sample_event() -> SampleChapterPublished {
    SampleChapterPublished {
        story_id: Uuid::parse_str("01948000-0000-7000-8000-000000000010").unwrap(),
        chapter_id: Uuid::parse_str("01948000-0000-7000-8000-000000000020").unwrap(),
        number: 42,
        author_id: Uuid::parse_str("01948000-0000-7000-8000-000000000030").unwrap(),
    }
}

fn noop_handler(
    _ctx: JobContext,
    _payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async { Ok(()) })
}

fn crash_after_commit_handler(
    ctx: JobContext,
    payload: Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), JobError>> + Send + 'static>> {
    Box::pin(async move {
        let event_id = payload["eventId"]
            .as_str()
            .expect("envelope eventId")
            .to_owned();
        let handler_key = "acc.once_handler".to_owned();

        // ALGORITHMS-MATH §6: dedupe insert + delta update in ONE transaction.
        with_tx(&ctx.db, |conn| {
            Box::pin(async move {
                let inserted: Option<String> = sqlx::query_scalar(
                    "insert into platform.acc_seen_events (event_id, handler_kind)
                     values ($1, $2)
                     on conflict (event_id, handler_kind) do nothing
                     returning event_id",
                )
                .bind(&event_id)
                .bind(&handler_key)
                .fetch_optional(&mut *conn)
                .await
                .map_err(|e| AppError::internal(anyhow!(e)))?;
                if inserted.is_some() {
                    sqlx::query(
                        "update platform.acc_effect_counter set val = val + 1 where id = 1",
                    )
                    .execute(&mut *conn)
                    .await
                    .map_err(|e| AppError::internal(anyhow!(e)))?;
                }
                Ok::<(), AppError>(())
            })
        })
        .await
        .expect("effect tx commits");

        // Simulate crash after committing the effect, before job is marked done.
        if ctx.attempt == 1 {
            return Err(JobError::Retry(anyhow!("simulated crash after commit")));
        }
        Ok(())
    })
}

fn empty_routes(router: Router<AppState>) -> Router<AppState> {
    router
}

fn alpha_routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/alpha/ping", get(|| async { "pong" }))
}

fn alpha_openapi() -> OpenApi {
    OpenApi::new(Info::new("alpha", "1.0.0"), Paths::new())
}

fn empty_openapi() -> OpenApi {
    OpenApi::new(Info::new("empty", "1.0.0"), Paths::new())
}

static ALPHA_JOBS: [JobHandlerDef; 1] = [JobHandlerDef {
    kind: "alpha.handle",
    handler: noop_handler,
    timeout: Duration::from_secs(5),
}];

static ALPHA_SUBS: [SubscriptionDef; 1] = [SubscriptionDef {
    event_kind: "catalog.chapter_published.v1",
    handler_kind: "alpha.handle",
}];

static ALPHA_SCHEDULES: [ScheduleDef; 1] = [ScheduleDef {
    kind: "alpha.handle",
    every: Some(Duration::from_secs(600)),
    cron_utc: None,
}];

static ALPHA_ERRORS: [ErrorCode; 1] = ["alpha.not_found"];

static BETA_JOBS: [JobHandlerDef; 2] = [
    JobHandlerDef {
        kind: "beta.handle",
        handler: noop_handler,
        timeout: Duration::from_secs(5),
    },
    JobHandlerDef {
        kind: "beta.other",
        handler: noop_handler,
        timeout: Duration::from_secs(5),
    },
];

static BETA_SUBS: [SubscriptionDef; 2] = [
    SubscriptionDef {
        event_kind: "catalog.chapter_published.v1",
        handler_kind: "beta.handle",
    },
    SubscriptionDef {
        event_kind: "catalog.other_event.v1",
        handler_kind: "beta.other",
    },
];

static BETA_ERRORS: [ErrorCode; 1] = ["beta.conflict"];

fn alpha_module() -> ModuleDef {
    ModuleDef {
        name: "alpha",
        routes: alpha_routes,
        openapi: alpha_openapi,
        jobs: &ALPHA_JOBS,
        subscriptions: &ALPHA_SUBS,
        schedules: &ALPHA_SCHEDULES,
        error_codes: &ALPHA_ERRORS,
        background: &[],
    }
}

fn beta_module() -> ModuleDef {
    ModuleDef {
        name: "beta",
        routes: empty_routes,
        openapi: empty_openapi,
        jobs: &BETA_JOBS,
        subscriptions: &BETA_SUBS,
        schedules: &[],
        error_codes: &BETA_ERRORS,
        background: &[],
    }
}

async fn fetch_jobs(db: &Db) -> Vec<(String, Option<String>, Value)> {
    let rows: Vec<(String, Option<String>, String)> = sqlx::query_as(
        "select kind, dedupe_key, payload::text
         from platform.jobs
         order by kind asc, id asc",
    )
    .fetch_all(db.pool())
    .await
    .unwrap();
    rows.into_iter()
        .map(|(k, d, p)| (k, d, serde_json::from_str(&p).expect("valid json payload")))
        .collect()
}

mod events {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fanout_two_subscribers() {
        run_with_timeout("events::fanout_two_subscribers", async {
            let t = TestDb::new().await;
            let registry = Registry::build(&[alpha_module(), beta_module()]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));
            let ev = sample_event();

            let mut conn = t.db.pool().acquire().await.unwrap();
            let event_id = emit(&mut conn, &registry, &clock, &ev)
                .await
                .expect("emit succeeds");
            assert_eq!(event_id.get_version_num(), 7, "eventId must be UUIDv7");

            let jobs = fetch_jobs(&t.db).await;
            assert_eq!(jobs.len(), 2, "must fan out to exactly 2 subscribers");

            assert_eq!(jobs[0].0, "alpha.handle");
            assert_eq!(
                jobs[0].1.as_deref(),
                Some(format!("{event_id}:alpha.handle").as_str())
            );
            assert_eq!(jobs[1].0, "beta.handle");
            assert_eq!(
                jobs[1].1.as_deref(),
                Some(format!("{event_id}:beta.handle").as_str())
            );

            for (_, _, payload) in &jobs {
                assert_eq!(payload["event"], "catalog.chapter_published.v1");
                assert_eq!(payload["eventId"], event_id.to_string());
                assert_eq!(payload["occurredAt"], "2030-06-15T10:00:00Z");
                assert_eq!(payload["data"]["number"], 42);
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_subscribers_no_jobs() {
        run_with_timeout("events::no_subscribers_no_jobs", async {
            let t = TestDb::new().await;
            let registry = Registry::build(&[alpha_module(), beta_module()]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));

            let mut conn = t.db.pool().acquire().await.unwrap();
            let event_id = emit(&mut conn, &registry, &clock, &UnusedEvent { id: 7 })
                .await
                .expect("emit with 0 subscribers succeeds");
            assert_eq!(event_id.get_version_num(), 7, "eventId must be UUIDv7");

            let count: i64 = sqlx::query_scalar("select count(*) from platform.jobs")
                .fetch_one(t.db.pool())
                .await
                .unwrap();
            assert_eq!(count, 0, "0 subscribers must insert 0 jobs");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn envelope_golden() {
        run_with_timeout("events::envelope_golden", async {
            let t = TestDb::new().await;
            let registry = Registry::build(&[alpha_module()]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));
            let fixed_id = Uuid::parse_str(FIXED_EVENT_ID).unwrap();
            let ev = sample_event();

            let mut conn = t.db.pool().acquire().await.unwrap();
            let returned = emit_with_id(&mut conn, &registry, &clock, fixed_id, &ev)
                .await
                .expect("emit_with_id succeeds");
            assert_eq!(returned, fixed_id);

            let raw = std::fs::read_to_string(fixture_path("event_envelope.json"))
                .expect("read event_envelope.json");
            let expected: Value = serde_json::from_str(&raw).expect("valid golden JSON");

            let jobs = fetch_jobs(&t.db).await;
            assert_eq!(jobs.len(), 1);
            assert_eq!(
                jobs[0].1.as_deref(),
                Some("01948000-0000-7000-8000-000000000001:alpha.handle")
            );
            assert_eq!(jobs[0].2, expected, "envelope must match golden file");

            let decoded: SampleChapterPublished =
                serde_json::from_value(jobs[0].2["data"].clone()).expect("data round-trips");
            assert_eq!(decoded, ev);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rollback_no_jobs() {
        run_with_timeout("events::rollback_no_jobs", async {
            let t = TestDb::new().await;
            let registry = Registry::build(&[alpha_module(), beta_module()]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));
            let ev = sample_event();

            let res: Result<(), AppError> = with_tx(&t.db, |conn| {
                Box::pin(async move {
                    emit(conn, &registry, &clock, &ev)
                        .await
                        .map_err(AppError::internal)?;
                    Err(AppError::conflict("acc.force_rollback"))
                })
            })
            .await;
            assert_eq!(res.unwrap_err().code, "acc.force_rollback");

            let count: i64 = sqlx::query_scalar("select count(*) from platform.jobs")
                .fetch_one(t.db.pool())
                .await
                .unwrap();
            assert_eq!(count, 0, "rolled-back tx must persist no outbox jobs");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn handler_effect_once_under_crash() {
        run_with_timeout("events::handler_effect_once_under_crash", async {
            let t = TestDb::new().await;
            sqlx::query(
                "create table platform.acc_seen_events (
                    event_id text not null,
                    handler_kind text not null,
                    primary key (event_id, handler_kind)
                )",
            )
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query(
                "create table platform.acc_effect_counter (
                    id int primary key,
                    val int not null
                )",
            )
            .execute(t.db.pool())
            .await
            .unwrap();
            sqlx::query("insert into platform.acc_effect_counter (id, val) values (1, 0)")
                .execute(t.db.pool())
                .await
                .unwrap();

            static ONCE_JOBS: [JobHandlerDef; 1] = [JobHandlerDef {
                kind: "acc.once_handler",
                handler: crash_after_commit_handler,
                timeout: Duration::from_secs(5),
            }];
            static ONCE_SUBS: [SubscriptionDef; 1] = [SubscriptionDef {
                event_kind: "catalog.chapter_published.v1",
                handler_kind: "acc.once_handler",
            }];
            let m = ModuleDef {
                name: "once_mod",
                routes: empty_routes,
                openapi: empty_openapi,
                jobs: &ONCE_JOBS,
                subscriptions: &ONCE_SUBS,
                schedules: &[],
                error_codes: &[],
                background: &[],
            };
            let registry = Registry::build(&[m]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));
            let fixed_id = Uuid::parse_str(FIXED_EVENT_ID).unwrap();

            let mut conn = t.db.pool().acquire().await.unwrap();
            emit_with_id(&mut conn, &registry, &clock, fixed_id, &sample_event())
                .await
                .unwrap();

            let shutdown = CancellationToken::new();
            let mut guard = TaskGuard::new(shutdown.clone());
            guard.push(tokio::spawn(run_worker(
                t.db.clone(),
                registry.job_handlers(),
                WorkerOptions {
                    concurrency: 1,
                    poll_interval: Duration::from_millis(10),
                    lock_for: Duration::from_secs(30),
                },
                shutdown,
            )));

            // Wait for attempt 1 to commit effect and release lock after simulated crash.
            wait_until(
                Duration::from_secs(5),
                "attempt 1 releases lock",
                || async {
                    let row: (i32, bool) = sqlx::query_as(
                        "select attempts::int, (locked_until is not null)
                         from platform.jobs where kind = 'acc.once_handler'",
                    )
                    .fetch_one(t.db.pool())
                    .await
                    .unwrap();
                    (
                        row.0 >= 1 && !row.1, // the retry may already have run
                        format!("attempts={}, locked={}", row.0, row.1),
                    )
                },
            )
            .await;

            // Make retry due immediately and wait for attempt 2 to finish.
            sqlx::query(
                "update platform.jobs
                 set run_at = now() - interval '1 second'
                 where kind = 'acc.once_handler'",
            )
            .execute(t.db.pool())
            .await
            .unwrap();
            wait_until(Duration::from_secs(5), "attempt 2 finishes job", || async {
                let row: (i32, bool, bool) = sqlx::query_as(
                    "select attempts::int, (finished_at is not null), (dead_at is not null)
                         from platform.jobs where kind = 'acc.once_handler'",
                )
                .fetch_one(t.db.pool())
                .await
                .unwrap();
                (
                    row.1,
                    format!("attempts={}, finished={}, dead={}", row.0, row.1, row.2),
                )
            })
            .await;

            // Redelivering the exact same event_id after completion is also a no-op.
            // (The redelivered row is a fresh job, so its attempt 1 also simulates a crash.)
            let mut conn2 = t.db.pool().acquire().await.unwrap();
            emit_with_id(&mut conn2, &registry, &clock, fixed_id, &sample_event())
                .await
                .unwrap();
            let redelivery_id: i64 = sqlx::query_scalar(
                "select id from platform.jobs
                 where kind = 'acc.once_handler'
                 order by id desc
                 limit 1",
            )
            .fetch_one(t.db.pool())
            .await
            .unwrap();
            wait_until(
                Duration::from_secs(5),
                "redelivery attempt 1 releases lock",
                || async {
                    let row: (i32, bool) = sqlx::query_as(
                        "select attempts::int, (locked_until is not null)
                         from platform.jobs where id = $1",
                    )
                    .bind(redelivery_id)
                    .fetch_one(t.db.pool())
                    .await
                    .unwrap();
                    (
                        row.0 >= 1 && !row.1, // the retry may already have run
                        format!("attempts={}, locked={}", row.0, row.1),
                    )
                },
            )
            .await;
            sqlx::query(
                "update platform.jobs set run_at = now() - interval '1 second' where id = $1",
            )
            .bind(redelivery_id)
            .execute(t.db.pool())
            .await
            .unwrap();
            wait_until(
                Duration::from_secs(5),
                "redelivery job finishes",
                || async {
                    let done: i64 = sqlx::query_scalar(
                        "select count(*) from platform.jobs
                     where kind = 'acc.once_handler' and finished_at is not null",
                    )
                    .fetch_one(t.db.pool())
                    .await
                    .unwrap();
                    (done == 2, format!("finished_jobs={done}/2"))
                },
            )
            .await;
            guard.stop().await;

            let counter: i32 =
                sqlx::query_scalar("select val from platform.acc_effect_counter where id = 1")
                    .fetch_one(t.db.pool())
                    .await
                    .unwrap();
            assert_eq!(
                counter, 1,
                "effect must be applied exactly once across crash + retry + redelivery"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_distinct_emits_get_distinct_ids() {
        run_with_timeout("events::two_distinct_emits_get_distinct_ids", async {
            let t = TestDb::new().await;
            let registry = Registry::build(&[alpha_module()]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));
            let ev = sample_event();

            let mut conn = t.db.pool().acquire().await.unwrap();
            let id1 = emit(&mut conn, &registry, &clock, &ev).await.unwrap();
            let id2 = emit(&mut conn, &registry, &clock, &ev).await.unwrap();
            assert_ne!(id1, id2, "each emit call must generate a distinct eventId");

            let jobs = fetch_jobs(&t.db).await;
            assert_eq!(jobs.len(), 2);
            let keys: HashSet<String> = jobs.into_iter().filter_map(|(_, k, _)| k).collect();
            assert_eq!(keys.len(), 2);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dedupe_key_blocks_duplicate_event_id() {
        run_with_timeout("events::dedupe_key_blocks_duplicate_event_id", async {
            let t = TestDb::new().await;
            let registry = Registry::build(&[alpha_module(), beta_module()]).unwrap();
            let clock = FixedClock::new(ts("2030-06-15T10:00:00Z"));
            let fixed_id = Uuid::parse_str(FIXED_EVENT_ID).unwrap();
            let ev = sample_event();

            let mut conn = t.db.pool().acquire().await.unwrap();
            emit_with_id(&mut conn, &registry, &clock, fixed_id, &ev)
                .await
                .unwrap();
            emit_with_id(&mut conn, &registry, &clock, fixed_id, &ev)
                .await
                .unwrap();

            let jobs = fetch_jobs(&t.db).await;
            assert_eq!(
                jobs.len(),
                2,
                "duplicate eventId must be deduped per subscriber"
            );
        })
        .await;
    }
}

mod module {
    use super::*;

    #[test]
    fn duplicate_job_kind_rejected() {
        static DUP_JOBS: [JobHandlerDef; 1] = [JobHandlerDef {
            kind: "alpha.handle",
            handler: noop_handler,
            timeout: Duration::from_secs(5),
        }];
        let m2 = ModuleDef {
            name: "other",
            routes: empty_routes,
            openapi: empty_openapi,
            jobs: &DUP_JOBS,
            subscriptions: &[],
            schedules: &[],
            error_codes: &[],
            background: &[],
        };
        let err = Registry::build(&[alpha_module(), m2])
            .err()
            .expect("duplicate job kind across modules must fail");
        assert!(
            err.to_string().contains("alpha.handle"),
            "error must name culprit job kind: {err}"
        );

        static INTRA_DUP: [JobHandlerDef; 2] = [
            JobHandlerDef {
                kind: "intra.dup",
                handler: noop_handler,
                timeout: Duration::from_secs(5),
            },
            JobHandlerDef {
                kind: "intra.dup",
                handler: noop_handler,
                timeout: Duration::from_secs(5),
            },
        ];
        let m_intra = ModuleDef {
            name: "intra",
            routes: empty_routes,
            openapi: empty_openapi,
            jobs: &INTRA_DUP,
            subscriptions: &[],
            schedules: &[],
            error_codes: &[],
            background: &[],
        };
        let err_intra = Registry::build(&[m_intra])
            .err()
            .expect("duplicate job kind within one module must fail");
        assert!(
            err_intra.to_string().contains("intra.dup"),
            "error must name culprit job kind: {err_intra}"
        );
    }

    #[test]
    fn duplicate_error_code_rejected() {
        static DUP_ERRORS: [ErrorCode; 1] = ["alpha.not_found"];
        let m2 = ModuleDef {
            name: "other",
            routes: empty_routes,
            openapi: empty_openapi,
            jobs: &[],
            subscriptions: &[],
            schedules: &[],
            error_codes: &DUP_ERRORS,
            background: &[],
        };
        let err = Registry::build(&[alpha_module(), m2])
            .err()
            .expect("duplicate error code across modules must fail");
        assert!(
            err.to_string().contains("alpha.not_found"),
            "error must name culprit error code: {err}"
        );

        static INTRA_ERRS: [ErrorCode; 2] = ["intra.bad", "intra.bad"];
        let m_intra = ModuleDef {
            name: "intra",
            routes: empty_routes,
            openapi: empty_openapi,
            jobs: &[],
            subscriptions: &[],
            schedules: &[],
            error_codes: &INTRA_ERRS,
            background: &[],
        };
        let err_intra = Registry::build(&[m_intra])
            .err()
            .expect("duplicate error code within one module must fail");
        assert!(
            err_intra.to_string().contains("intra.bad"),
            "error must name culprit error code: {err_intra}"
        );
    }

    #[test]
    fn unknown_handler_rejected() {
        static BAD_SUBS: [SubscriptionDef; 1] = [SubscriptionDef {
            event_kind: "catalog.chapter_published.v1",
            handler_kind: "ghost.missing_handler",
        }];
        let m = ModuleDef {
            name: "bad",
            routes: empty_routes,
            openapi: empty_openapi,
            jobs: &[],
            subscriptions: &BAD_SUBS,
            schedules: &[],
            error_codes: &[],
            background: &[],
        };
        let err = Registry::build(&[alpha_module(), m])
            .err()
            .expect("subscription to unknown handler must fail");
        assert!(
            err.to_string().contains("ghost.missing_handler"),
            "error must name unknown handler: {err}"
        );
    }

    #[test]
    fn bad_event_kind_rejected() {
        let bad_kinds: [&'static str; 7] = [
            "",
            "bad",
            "Catalog.foo.v1",
            "a.b.1",
            "a.b.v",
            "a.b.v1.extra",
            "a-b.c.v1",
        ];
        for &kind in &bad_kinds {
            let subs = Box::leak(Box::new([SubscriptionDef {
                event_kind: kind,
                handler_kind: "alpha.handle",
            }]));
            let m = ModuleDef {
                name: "bad_ev",
                routes: empty_routes,
                openapi: empty_openapi,
                jobs: &[],
                subscriptions: subs,
                schedules: &[],
                error_codes: &[],
                background: &[],
            };
            let err = Registry::build(&[alpha_module(), m])
                .err()
                .unwrap_or_else(|| panic!("event kind {kind:?} must be rejected"));
            assert!(
                err.to_string().contains(kind),
                "error for {kind:?} must name culprit: {err}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn registry_collects_all_metadata() {
        run_with_timeout("module::registry_collects_all_metadata", async {
            let t = TestDb::new().await;
            let registry = Arc::new(Registry::build(&[alpha_module(), beta_module()]).unwrap());

            let job_kinds: HashSet<&str> = registry
                .job_handlers()
                .into_iter()
                .map(|h| h.kind)
                .collect();
            assert_eq!(
                job_kinds,
                HashSet::from(["alpha.handle", "beta.handle", "beta.other"])
            );

            let sched_kinds: Vec<&str> = registry.schedules().into_iter().map(|s| s.kind).collect();
            assert_eq!(sched_kinds, vec!["alpha.handle"]);

            let err_codes: HashSet<&str> = registry.error_codes().into_iter().collect();
            assert_eq!(
                err_codes,
                HashSet::from(["alpha.not_found", "beta.conflict"])
            );

            let subs: HashSet<&str> = registry
                .subscribers("catalog.chapter_published.v1")
                .iter()
                .copied()
                .collect();
            assert_eq!(subs, HashSet::from(["alpha.handle", "beta.handle"]));
            assert_eq!(
                registry.subscribers("catalog.other_event.v1"),
                &["beta.other"]
            );
            assert!(registry.subscribers("catalog.none.v1").is_empty());

            let state = AppState {
                db: t.db.clone(),
                ports: Arc::new(Ports::default()),
                config: Arc::new(test_config()),
                clock: Arc::new(FixedClock::new(ts("2030-06-15T10:00:00Z"))),
                registry: registry.clone(),
            };
            let cloned = state.clone();
            assert_eq!(
                cloned.registry.subscribers("catalog.other_event.v1"),
                &["beta.other"]
            );
        })
        .await;
    }

    #[test]
    fn routes_and_openapi_merge() {
        let m = alpha_module();
        let _router: Router<AppState> = (m.routes)(Router::new());
        let doc: OpenApi = (m.openapi)();
        assert_eq!(doc.info.title, "alpha");
        assert_eq!(doc.info.version, "1.0.0");
    }
}
