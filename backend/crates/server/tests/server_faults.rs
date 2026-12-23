//! M0-06a, the coder's own tests: replaced error answers, panics, the end of the drain.

use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use http_body_util::BodyExt;
use kernel::SystemClock;
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use url::Url;

fn db_url(t: &TestDb) -> String {
    let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    let mut url = Url::parse(&admin).unwrap();
    url.set_path(&format!("/{}", t.name()));
    url.to_string()
}

fn state(t: &TestDb) -> AppState {
    let config = Config::from_map(&HashMap::from([
        ("VOCUC_DATABASE_URL".to_owned(), db_url(t)),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://thuvienvocuc.example".to_owned(),
        ),
    ]))
    .expect("valid config");
    AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&[]).expect("empty registry")),
    }
}

async fn fetch(app: &Router, uri: &str) -> Response {
    let request = Request::builder()
        .uri(uri)
        .header("x-request-id", "own-1")
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

async fn text(response: Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn only_errors_without_json_are_replaced() {
    let t = TestDb::new().await;
    let extra = Router::new()
        .route(
            "/__test/encoded",
            get(|| async {
                (
                    StatusCode::CONFLICT,
                    [
                        (header::CONTENT_LENGTH, "4"),
                        (header::CONTENT_ENCODING, "gzip"),
                        (header::RETRY_AFTER, "7"),
                    ],
                    "text",
                )
            }),
        )
        .route(
            "/__test/json",
            get(|| async {
                let body = axum::Json(serde_json::json!({ "own": true }));
                (StatusCode::BAD_REQUEST, body).into_response()
            }),
        )
        .route(
            "/__test/moved",
            get(|| async { (StatusCode::FOUND, "moved") }),
        )
        .route(
            "/__test/broken",
            get(|| async { (StatusCode::BAD_GATEWAY, "broken") }),
        );
    let app = server::http::build_router(state(&t), &[], extra);

    let encoded = fetch(&app, "/__test/encoded").await;
    assert_eq!(encoded.status(), StatusCode::CONFLICT);
    assert_eq!(encoded.headers()[header::RETRY_AFTER], "7");
    assert_eq!(encoded.headers()[header::CONTENT_TYPE], "application/json");
    assert!(!encoded.headers().contains_key(header::CONTENT_ENCODING));
    let length = encoded.headers().get(header::CONTENT_LENGTH).cloned();
    let body = text(encoded).await;
    if let Some(length) = length {
        assert_eq!(length.to_str().unwrap(), body.len().to_string());
    }
    let json: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["error"]["code"], "server.bad_request");
    assert_eq!(json["error"]["requestId"], "own-1");

    let broken = fetch(&app, "/__test/broken").await;
    assert_eq!(broken.status(), StatusCode::BAD_GATEWAY);
    let json: Value = serde_json::from_str(&text(broken).await).unwrap();
    assert_eq!(json["error"]["requestId"], "own-1");

    let kept = fetch(&app, "/__test/json").await;
    assert_eq!(kept.status(), StatusCode::BAD_REQUEST);
    assert_eq!(text(kept).await, r#"{"own":true}"#);
    assert_eq!(text(fetch(&app, "/__test/moved").await).await, "moved");
}

/// After the drain no handler may go on or start: the background tasks stop next.
#[tokio::test]
async fn closing_ends_open_requests_and_starts_no_new_one() {
    let t = TestDb::new().await;
    let started = Arc::new(tokio::sync::Notify::new());
    let ran_late = Arc::new(AtomicBool::new(false));
    let (on_start, on_late) = (Arc::clone(&started), Arc::clone(&ran_late));
    let extra = Router::new()
        .route(
            "/__test/open",
            get(move || async move {
                on_start.notify_one();
                std::future::pending::<()>().await;
            }),
        )
        .route(
            "/__test/late",
            get(move || async move { on_late.store(true, Ordering::SeqCst) }),
        );
    let closing = CancellationToken::new();
    let app = server::http::build_closable_router(state(&t), &[], extra, closing.clone());

    let open = {
        let app = app.clone();
        tokio::spawn(async move { fetch(&app, "/__test/open").await })
    };
    started.notified().await;
    closing.cancel();
    let ended = tokio::time::timeout(Duration::from_secs(5), open)
        .await
        .expect("the open request must end at once")
        .unwrap();
    for response in [ended, fetch(&app, "/__test/late").await] {
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(text(response).await.contains("server.timeout"));
    }
    assert!(!ran_late.load(Ordering::SeqCst));
}

#[tokio::test]
async fn check_names_what_is_wrong() {
    let t = TestDb::new().await;
    let check = || {
        let out = Command::new(env!("CARGO_BIN_EXE_vocuc"))
            .arg("check")
            .env("VOCUC_DATABASE_URL", db_url(&t))
            .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
            .output()
            .expect("run vocuc check");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), stderr)
    };
    assert_eq!(check(), (Some(0), String::new()));

    sqlx::query("delete from _sqlx_migrations where version = 1")
        .execute(t.db.pool())
        .await
        .unwrap();
    let (code, stderr) = check();
    assert_eq!(code, Some(1));
    assert!(
        stderr.contains("check failed: pending migrations"),
        "{stderr}"
    );

    sqlx::query("alter table _sqlx_migrations rename to gone")
        .execute(t.db.pool())
        .await
        .unwrap();
    let (code, stderr) = check();
    assert_eq!(code, Some(1));
    assert!(stderr.contains("does not exist"), "{stderr}");
}
