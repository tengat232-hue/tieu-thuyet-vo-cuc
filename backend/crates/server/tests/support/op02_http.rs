//! What the web server logs: why it is not ready, known methods, the reason of a 500.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use kernel::SystemClock;
use platform::jobs::{NewJob, WorkerOptions, enqueue, run_worker};
use platform::testing::TestDb;
use platform::{AppState, Db, Ports, Registry};
use server::modules::modules;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::common::{Gate, Proxy, listen, password, settings, until};

fn app(db: Db) -> Router {
    let state = AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(settings(&[]).unwrap()),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&modules()).expect("registry")),
    };
    server::http::build_router(state, &modules(), Router::new())
}

async fn ask(app: &Router, method: &str, path: &str) -> StatusCode {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(request).await.unwrap().status()
}

#[tokio::test]
async fn ready_logs_a_change_and_not_a_probe() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let proxy = Proxy::start().await;
    let app = app(proxy.db(test.name(), 2).await);
    for outage in 1..=2 {
        for _ in 0..3 {
            assert_eq!(ask(&app, "GET", "/ready").await, 200);
        }
        assert_eq!(lines.with("not ready").len(), outage - 1);
        assert_eq!(lines.with("ready again").len(), outage - 1);

        proxy.set(Gate::Shut);
        // At the same moment and one after the other.
        let probes = (0..3).map(|_| ask(&app, "GET", "/ready"));
        for status in futures::future::join_all(probes).await {
            assert_eq!(status, 503);
        }
        assert_eq!(ask(&app, "GET", "/ready").await, 503);
        let failed = lines.with("not ready");
        assert_eq!(failed.len(), outage, "one line for the change: {failed:?}");
        let line = failed.last().unwrap();
        assert_eq!(line["level"], "WARN");
        assert!(!line["error"].as_str().unwrap().is_empty(), "the reason");
        proxy.set(Gate::Open);
    }
    assert!(!lines.text().contains(&password()));
}

#[tokio::test]
async fn ready_names_the_missing_migrations() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let app = app(test.db.clone());
    sqlx::query("delete from _sqlx_migrations where version = 5")
        .execute(test.db.pool())
        .await
        .unwrap();
    for _ in 0..2 {
        assert_eq!(ask(&app, "GET", "/ready").await, 503);
    }
    let failed = lines.with("not ready");
    assert_eq!(failed.len(), 1, "also when the first probe fails");
    assert_eq!(failed[0]["error"], "migrations not applied: 5");
}

#[tokio::test]
async fn the_request_log_knows_nine_methods() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let app = app(test.db.clone());
    let long = "X".repeat(5_000);
    let known = [
        "GET", "HEAD", "POST", "PUT", "DELETE", "CONNECT", "OPTIONS", "TRACE", "PATCH",
    ];
    for method in known {
        ask(&app, method, "/health").await;
    }
    for method in ["BREW", "get", "GETT", "PROPFIND", long.as_str()] {
        ask(&app, method, "/health").await;
    }
    let logged = lines.with("request");
    let mut methods: Vec<&str> = logged
        .iter()
        .map(|line| line["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods.split_off(9), ["<other>"; 5]);
    assert_eq!(methods, known);
}

#[tokio::test]
async fn a_failed_request_names_the_reason() {
    let (lines, _guard) = listen();
    let test = TestDb::new().await;
    let mut proxy = Proxy::start().await;
    let app = app(proxy.db(test.name(), 3).await);
    let paths = [
        "/api/v1/stories",
        "/api/v1/stories/khong-co",
        "/api/v1/stories/khong-co/chapters/1",
    ];
    for path in paths {
        let status = ask(&app, "GET", path).await;
        assert_ne!(status, 500, "{path} works while the database runs");
    }
    proxy.stop_listening().await;
    let answers = paths.map(|path| ask(&app, "GET", path));
    for status in futures::future::join_all(answers).await {
        assert_eq!(status, 500);
    }
    let mut errors = lines.json();
    errors.retain(|line| line["level"] == "ERROR");
    assert_eq!(errors.len(), 3, "{errors:?}");
    for line in errors {
        assert!(line.to_string().contains("refused"), "{line}");
    }
    assert!(!lines.text().contains(&password()));
}

#[tokio::test]
async fn the_partition_job_keeps_the_cause() {
    let test = TestDb::new().await;
    sqlx::query("drop function stats.ensure_read_partitions(date)")
        .execute(test.db.pool())
        .await
        .unwrap();
    let job = NewJob {
        kind: "stats.partition",
        ..NewJob::default()
    };
    let mut conn = test.db.pool().acquire().await.unwrap();
    enqueue(&mut conn, job).await.unwrap().expect("a new job");
    drop(conn);
    let handlers = Registry::build(&modules()).unwrap().job_handlers();
    let options = WorkerOptions {
        poll_interval: Duration::from_millis(20),
        ..WorkerOptions::default()
    };
    let stop = CancellationToken::new();
    let worker = tokio::spawn(run_worker(
        test.db.clone(),
        handlers,
        options,
        stop.clone(),
    ));
    let mut cause = None;
    until("the job fails", async || {
        cause = sqlx::query_scalar::<_, Option<String>>("select last_error from platform.jobs")
            .fetch_one(test.db.pool())
            .await
            .unwrap();
        cause.is_some()
    })
    .await;
    stop.cancel();
    worker.await.unwrap();
    let cause = cause.unwrap();
    assert!(cause.contains("ensure_read_partitions"), "{cause}");
}
