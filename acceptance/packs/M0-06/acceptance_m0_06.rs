//! Acceptance tests for M0-06 (server: vocuc binary, middleware, health/ready, OpenAPI).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-06/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/server/Cargo.toml` [dev-dependencies]:
//! axum, flate2, http-body-util, kernel,
//! `platform = { path = "../platform", features = ["testing"] }`,
//! serde_json, sqlx, tokio (features: macros, rt, rt-multi-thread, net,
//! io-util, sync, time, process), tower (features: util), tracing, url.
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Extension};
use axum::http::{Request, StatusCode, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use flate2::read::GzDecoder;
use http_body_util::BodyExt;
use kernel::{AppError, RequestId, SystemClock, Timestamp};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, Ports, Registry, migrate};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;
use url::Url;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const BODY_LIMIT_BYTES: usize = 65_536;

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_with_db(base: &str, db_name: &str) -> String {
    let mut u = Url::parse(base).expect("valid postgres URL");
    u.set_path(&format!("/{db_name}"));
    u.to_string()
}

fn config_for(db_url: &str, extra: &[(&str, &str)]) -> Config {
    let mut map = HashMap::new();
    map.insert("VOCUC_DATABASE_URL".to_owned(), db_url.to_owned());
    map.insert(
        "VOCUC_PUBLIC_ORIGIN".to_owned(),
        "https://thuvienvocuc.example".to_owned(),
    );
    for &(k, v) in extra {
        map.insert((*k).to_owned(), (*v).to_owned());
    }
    Config::from_map(&map).expect("valid test config")
}

fn log_buffer() -> &'static BufWriter {
    static LOG_BUF: OnceLock<BufWriter> = OnceLock::new();
    LOG_BUF.get_or_init(|| {
        let buf = BufWriter::default();
        let sub = platform::json_subscriber("info", buf.clone());
        tracing::subscriber::set_global_default(sub).expect("install global tracing subscriber");
        buf
    })
}

fn make_state(db: Db, cfg: Config) -> AppState {
    let _ = log_buffer();
    AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(cfg),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&[]).expect("empty registry builds")),
    }
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

async fn read_json(resp: axum::response::Response) -> (StatusCode, axum::http::HeaderMap, Value) {
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|e| panic!("expected JSON body ({status}), got {bytes:?}: {e}"));
    (status, headers, body)
}

fn is_valid_req_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn kill_and_wait(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

struct TempDbGuard {
    name: String,
    admin: String,
}

impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let name = self.name.clone();
        let admin = self.admin.clone();
        let _ = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("drop runtime");
            rt.block_on(async move {
                if let Ok(Ok(mut conn)) =
                    tokio::time::timeout(Duration::from_secs(5), PgConnection::connect(&admin))
                        .await
                {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(5),
                        sqlx::query(&format!("drop database if exists {name} with (force)"))
                            .execute(&mut conn),
                    )
                    .await;
                    let _ = conn.close().await;
                }
            });
        })
        .join();
    }
}

#[derive(Clone, Default)]
struct BufWriter(Arc<Mutex<Vec<u8>>>);

impl BufWriter {
    fn lines(&self) -> Vec<String> {
        let raw = self.0.lock().unwrap().clone();
        String::from_utf8_lossy(&raw)
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

struct BufGuard(Arc<Mutex<Vec<u8>>>);

impl io::Write for BufGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for BufWriter {
    type Writer = BufGuard;

    fn make_writer(&'a self) -> Self::Writer {
        BufGuard(self.0.clone())
    }
}

fn test_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/__test/echo",
            post(|body: Bytes| async move { Json(json!({ "len": body.len() })) }),
        )
        .route(
            "/__test/boom",
            get(|| async {
                panic!("simulated handler panic with secret-internal-detail");
                #[allow(unreachable_code)]
                ""
            }),
        )
        .route(
            "/__test/ip",
            get(
                |Extension(ip): Extension<server::http::ClientIp>| async move {
                    Json(json!({ "ip": ip.0.to_string() }))
                },
            ),
        )
        .route(
            "/__test/big",
            get(|| async { Json(json!({ "data": "x".repeat(2048) })) }),
        )
        .route(
            "/__test/sleep",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(12)).await;
                Json(json!({ "status": "too_late" }))
            }),
        )
        .route(
            "/__test/invalid",
            get(|Extension(req_id): Extension<RequestId>| async move {
                let fields = BTreeMap::from([("title".to_owned(), "too_short")]);
                server::error::error_response(&AppError::invalid("acc.invalid", fields), &req_id)
            }),
        )
}

mod http {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn health_no_db() {
        run_with_timeout("http::health_no_db", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], Router::new());
            // Drop the database so PostgreSQL cannot answer queries.
            drop(t);

            let req = Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap();
            let (status, headers, body) = read_json(app.oneshot(req).await.unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["status"], "ok");
            assert!(headers.get("x-request-id").is_some());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ready_reflects_db() {
        run_with_timeout("http::ready_reflects_db", async {
            // 1. Migrated DB -> 200 ok.
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], Router::new());
            let req = Request::builder()
                .uri("/ready")
                .body(Body::empty())
                .unwrap();
            let (status, _, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["status"], "ok");

            // 2. DB dropped (unreachable) -> 503.
            drop(t);
            let req_down = Request::builder()
                .uri("/ready")
                .body(Body::empty())
                .unwrap();
            let (status_down, headers_down, body_down) =
                read_json(app.oneshot(req_down).await.unwrap()).await;
            assert_eq!(status_down, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(body_down["error"]["code"], "server.not_ready");
            assert_eq!(
                body_down["error"]["requestId"].as_str(),
                headers_down
                    .get("x-request-id")
                    .and_then(|v| v.to_str().ok())
            );

            // 3. DB up but unmigrated (pending migrations) -> 503.
            let admin = admin_url();
            let unmig_name = format!("vocuc_unmig_{}", std::process::id());
            let mut conn = PgConnection::connect(&admin).await.unwrap();
            sqlx::query(&format!("create database {unmig_name}"))
                .execute(&mut conn)
                .await
                .unwrap();
            conn.close().await.unwrap();
            let _guard = TempDbGuard {
                name: unmig_name.clone(),
                admin: admin.clone(),
            };
            let unmig_url = url_with_db(&admin, &unmig_name);
            let unmig_cfg = config_for(&unmig_url, &[]);
            let unmig_db = Db::connect(&unmig_cfg).await.unwrap();
            let unmig_app =
                server::http::build_router(make_state(unmig_db, unmig_cfg), &[], Router::new());
            let req_unmig = Request::builder()
                .uri("/ready")
                .body(Body::empty())
                .unwrap();
            let (st_unmig, _, body_unmig) =
                read_json(unmig_app.oneshot(req_unmig).await.unwrap()).await;
            assert_eq!(st_unmig, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(body_unmig["error"]["code"], "server.not_ready");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn request_id_echo_and_replace() {
        run_with_timeout("http::request_id_echo_and_replace", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], Router::new());

            // Valid IDs (including exact 64-char limit) are echoed verbatim.
            let max_valid = "a".repeat(64);
            for good in ["req-ABC-123", max_valid.as_str()] {
                let req = Request::builder()
                    .uri("/health")
                    .header("x-request-id", good)
                    .body(Body::empty())
                    .unwrap();
                let resp = app.clone().oneshot(req).await.unwrap();
                assert_eq!(
                    resp.headers()
                        .get("x-request-id")
                        .and_then(|v| v.to_str().ok()),
                    Some(good)
                );
            }

            // Invalid IDs (65 chars, underscore, space/symbols, empty) are replaced.
            let too_long = "a".repeat(65);
            for bad in [too_long.as_str(), "bad_id", "bad id!", ""] {
                let req = Request::builder()
                    .uri("/health")
                    .header("x-request-id", bad)
                    .body(Body::empty())
                    .unwrap();
                let resp = app.clone().oneshot(req).await.unwrap();
                let got = resp
                    .headers()
                    .get("x-request-id")
                    .and_then(|v| v.to_str().ok())
                    .expect("response carries x-request-id");
                assert_ne!(got, bad, "invalid id {bad:?} must be replaced");
                assert!(is_valid_req_id(got), "replacement {got:?} must be valid");
            }

            // Missing ID generates a valid one.
            let req = Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            let got = resp
                .headers()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .expect("response carries generated x-request-id");
            assert!(is_valid_req_id(got), "generated {got:?} must be valid");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn not_found_envelope() {
        run_with_timeout("http::not_found_envelope", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], Router::new());

            let req = Request::builder()
                .uri("/api/v1/does-not-exist")
                .header("x-request-id", "nf-test-1")
                .body(Body::empty())
                .unwrap();
            let (status, headers, body) = read_json(app.oneshot(req).await.unwrap()).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(
                headers.get("x-request-id").and_then(|v| v.to_str().ok()),
                Some("nf-test-1")
            );
            assert_eq!(body["error"]["code"], "server.not_found");
            assert_eq!(body["error"]["requestId"], "nf-test-1");
            assert!(body["error"]["message"].is_string());
            assert!(body["error"].get("fields").is_none());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn app_error_envelope() {
        run_with_timeout("http::app_error_envelope", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], test_routes());

            let req = Request::builder()
                .uri("/__test/invalid")
                .header("x-request-id", "err-env-1")
                .body(Body::empty())
                .unwrap();
            let (status, _, body) = read_json(app.oneshot(req).await.unwrap()).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(body["error"]["code"], "acc.invalid");
            assert_eq!(body["error"]["requestId"], "err-env-1");
            assert_eq!(body["error"]["fields"]["title"], "too_short");
            assert!(body["error"]["message"].is_string());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn body_limit_413() {
        run_with_timeout("http::body_limit_413", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], test_routes());

            // Exact limit: 65,536 bytes -> 200.
            let ok_req = Request::builder()
                .method("POST")
                .uri("/__test/echo")
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(Body::from(vec![b'a'; BODY_LIMIT_BYTES]))
                .unwrap();
            let (st_ok, _, body_ok) = read_json(app.clone().oneshot(ok_req).await.unwrap()).await;
            assert_eq!(st_ok, StatusCode::OK);
            assert_eq!(body_ok["len"], BODY_LIMIT_BYTES);

            // One byte over limit: 65,537 bytes -> 413 envelope.
            let over_req = Request::builder()
                .method("POST")
                .uri("/__test/echo")
                .header("x-request-id", "big-body-1")
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(Body::from(vec![b'a'; BODY_LIMIT_BYTES + 1]))
                .unwrap();
            let (st_over, headers_over, body_over) =
                read_json(app.oneshot(over_req).await.unwrap()).await;
            assert_eq!(st_over, StatusCode::PAYLOAD_TOO_LARGE);
            assert_eq!(
                headers_over
                    .get("x-request-id")
                    .and_then(|v| v.to_str().ok()),
                Some("big-body-1")
            );
            assert_eq!(body_over["error"]["code"], "server.body_too_large");
            assert_eq!(body_over["error"]["requestId"], "big-body-1");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn panic_500_and_survives() {
        run_with_timeout("http::panic_500_and_survives", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], test_routes());

            let req = Request::builder()
                .uri("/__test/boom")
                .header("x-request-id", "panic-1")
                .body(Body::empty())
                .unwrap();
            let (status, headers, body) = read_json(app.clone().oneshot(req).await.unwrap()).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(
                headers.get("x-request-id").and_then(|v| v.to_str().ok()),
                Some("panic-1")
            );
            assert_eq!(body["error"]["code"], "internal.error");
            assert_eq!(body["error"]["requestId"], "panic-1");
            assert!(
                !body.to_string().contains("secret-internal-detail"),
                "panic details must never leak into response body: {body}"
            );

            // Subsequent request continues to be served cleanly.
            let health_req = Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap();
            let (st_ok, _, body_ok) = read_json(app.oneshot(health_req).await.unwrap()).await;
            assert_eq!(st_ok, StatusCode::OK);
            assert_eq!(body_ok["status"], "ok");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn real_ip_only_from_trusted_proxy() {
        run_with_timeout("http::real_ip_only_from_trusted_proxy", async {
            let t = TestDb::new().await;
            let db_url = url_with_db(&admin_url(), t.name());

            let cfg_trusted = config_for(&db_url, &[("VOCUC_TRUSTED_PROXY", "172.18.0.1")]);
            let app = server::http::build_router(
                make_state(t.db.clone(), cfg_trusted),
                &[],
                test_routes(),
            );

            // Trusted peer + valid X-Real-IP -> uses X-Real-IP.
            let mut req1 = Request::builder()
                .uri("/__test/ip")
                .header("x-real-ip", "203.0.113.42")
                .body(Body::empty())
                .unwrap();
            req1.extensions_mut().insert(ConnectInfo(
                "172.18.0.1:45678".parse::<SocketAddr>().unwrap(),
            ));
            let (_, _, b1) = read_json(app.clone().oneshot(req1).await.unwrap()).await;
            assert_eq!(b1["ip"], "203.0.113.42");

            // Trusted peer + malformed X-Real-IP -> falls back to peer IP.
            let mut req2 = Request::builder()
                .uri("/__test/ip")
                .header("x-real-ip", "not-an-ip")
                .body(Body::empty())
                .unwrap();
            req2.extensions_mut().insert(ConnectInfo(
                "172.18.0.1:45678".parse::<SocketAddr>().unwrap(),
            ));
            let (_, _, b2) = read_json(app.clone().oneshot(req2).await.unwrap()).await;
            assert_eq!(b2["ip"], "172.18.0.1");

            // Untrusted peer + X-Real-IP -> ignores header, keeps peer IP.
            let mut req3 = Request::builder()
                .uri("/__test/ip")
                .header("x-real-ip", "203.0.113.42")
                .body(Body::empty())
                .unwrap();
            req3.extensions_mut()
                .insert(ConnectInfo("10.0.0.5:12345".parse::<SocketAddr>().unwrap()));
            let (_, _, b3) = read_json(app.oneshot(req3).await.unwrap()).await;
            assert_eq!(b3["ip"], "10.0.0.5");

            // No trusted proxy configured -> always ignores X-Real-IP.
            let cfg_none = config_for(&db_url, &[]);
            let app_none =
                server::http::build_router(make_state(t.db.clone(), cfg_none), &[], test_routes());
            let mut req4 = Request::builder()
                .uri("/__test/ip")
                .header("x-real-ip", "203.0.113.42")
                .body(Body::empty())
                .unwrap();
            req4.extensions_mut().insert(ConnectInfo(
                "172.18.0.1:45678".parse::<SocketAddr>().unwrap(),
            ));
            let (_, _, b4) = read_json(app_none.oneshot(req4).await.unwrap()).await;
            assert_eq!(b4["ip"], "172.18.0.1");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn logs_have_no_query_or_cookie() {
        run_with_timeout("http::logs_have_no_query_or_cookie", async {
            let writer = log_buffer();
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], test_routes());

            let req_cookie = Request::builder()
                .uri("/health?token=TOP_SECRET_QUERY_VALUE")
                .header("x-request-id", "log-cookie-1")
                .header(header::COOKIE, "__Host-vc_session=TOP_SECRET_COOKIE_VALUE")
                .body(Body::empty())
                .unwrap();
            let resp1 = app.clone().oneshot(req_cookie).await.unwrap();
            assert_eq!(resp1.status(), StatusCode::OK);

            let req_no_cookie = Request::builder()
                .uri("/health")
                .header("x-request-id", "log-nocookie-2")
                .body(Body::empty())
                .unwrap();
            let resp2 = app.oneshot(req_no_cookie).await.unwrap();
            assert_eq!(resp2.status(), StatusCode::OK);

            let raw_lines = writer.lines();
            assert!(!raw_lines.is_empty(), "expected structured JSON log lines");
            let joined = raw_lines.join("\n");
            assert!(
                !joined.contains("TOP_SECRET_QUERY_VALUE"),
                "log leaked query value: {joined}"
            );
            assert!(
                !joined.contains("TOP_SECRET_COOKIE_VALUE"),
                "log leaked cookie value: {joined}"
            );

            let parsed: Vec<Value> = raw_lines
                .iter()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect();
            let find_has_cookie = |req_id: &str| {
                parsed.iter().find_map(|v| {
                    let in_top = v.get("request_id").and_then(Value::as_str) == Some(req_id);
                    let in_span = v
                        .get("span")
                        .and_then(|s| s.get("request_id"))
                        .and_then(Value::as_str)
                        == Some(req_id);
                    if !(in_top || in_span) {
                        return None;
                    }
                    v.get("has_cookie")
                        .or_else(|| v.get("span").and_then(|s| s.get("has_cookie")))
                        .and_then(Value::as_bool)
                })
            };
            assert_eq!(
                find_has_cookie("log-cookie-1"),
                Some(true),
                "expected has_cookie=true in logs: {joined}"
            );
            assert_eq!(
                find_has_cookie("log-nocookie-2"),
                Some(false),
                "expected has_cookie=false in logs: {joined}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gzip_applied() {
        run_with_timeout("http::gzip_applied", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], test_routes());

            // JSON > 1 KB with Accept-Encoding: gzip -> compressed.
            let big_req = Request::builder()
                .uri("/__test/big")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap();
            let big_resp = app.clone().oneshot(big_req).await.unwrap();
            assert_eq!(big_resp.status(), StatusCode::OK);
            assert_eq!(
                big_resp
                    .headers()
                    .get(header::CONTENT_ENCODING)
                    .and_then(|v| v.to_str().ok()),
                Some("gzip")
            );
            let compressed = big_resp.into_body().collect().await.unwrap().to_bytes();
            let mut decoded = String::new();
            GzDecoder::new(&compressed[..])
                .read_to_string(&mut decoded)
                .expect("valid gzip stream");
            let body: Value = serde_json::from_str(&decoded).expect("decompressed JSON");
            assert_eq!(body["data"].as_str().unwrap().len(), 2048);

            // JSON < 1 KB with Accept-Encoding: gzip -> NOT compressed.
            let small_req = Request::builder()
                .uri("/health")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap();
            let small_resp = app.oneshot(small_req).await.unwrap();
            assert_eq!(small_resp.status(), StatusCode::OK);
            assert!(
                small_resp.headers().get(header::CONTENT_ENCODING).is_none(),
                "responses <= 1 KB must not be compressed"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn timeout_503() {
        run_with_timeout("http::timeout_503", async {
            let t = TestDb::new().await;
            let cfg = config_for(&url_with_db(&admin_url(), t.name()), &[]);
            let app = server::http::build_router(make_state(t.db.clone(), cfg), &[], test_routes());

            let started = Instant::now();
            let req = Request::builder()
                .uri("/__test/sleep")
                .header("x-request-id", "timeout-1")
                .body(Body::empty())
                .unwrap();
            let (status, headers, body) = read_json(app.oneshot(req).await.unwrap()).await;
            let elapsed = started.elapsed();

            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(
                headers.get("x-request-id").and_then(|v| v.to_str().ok()),
                Some("timeout-1")
            );
            assert_eq!(body["error"]["code"], "server.timeout");
            assert_eq!(body["error"]["requestId"], "timeout-1");
            assert!(
                elapsed >= Duration::from_secs(9) && elapsed < Duration::from_secs(12),
                "expected ~10 s timeout, got {elapsed:?}"
            );
        })
        .await;
    }
}

mod cli {
    use super::*;

    fn vocuc_bin() -> &'static str {
        env!("CARGO_BIN_EXE_vocuc")
    }

    /// Raw HTTP/1.1 GET; returns the whole response text ("" if the server is down).
    async fn http_get(addr: std::net::SocketAddr, path: &str) -> String {
        let Ok(mut s) = TcpStream::connect(addr).await else {
            return String::new();
        };
        let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        if s.write_all(req.as_bytes()).await.is_err() {
            return String::new();
        }
        let mut resp = String::new();
        let _ = s.read_to_string(&mut resp).await;
        resp
    }

    /// Starts `vocuc serve` on a free port and waits until /health answers 200.
    async fn spawn_serve(
        t: &TestDb,
        extra_env: &[(&str, &str)],
    ) -> (ChildGuard, std::net::SocketAddr) {
        let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        let mut cmd = Command::new(vocuc_bin());
        cmd.arg("serve")
            .env("VOCUC_BIND", addr.to_string())
            .env("VOCUC_DATABASE_URL", url_with_db(&admin_url(), t.name()))
            .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut guard = ChildGuard(Some(cmd.spawn().expect("spawn vocuc serve")));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if http_get(addr, "/health").await.starts_with("HTTP/1.1 200") {
                return (guard, addr);
            }
            if Instant::now() >= deadline {
                guard.kill_and_wait();
                panic!("vocuc serve did not become ready on {addr}");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Test routes are compiled into debug builds but served only with an explicit opt-in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_routes_need_explicit_opt_in() {
        run_with_timeout("cli::test_routes_need_explicit_opt_in", async {
            let t = TestDb::new().await;
            let (_off, addr_off) = spawn_serve(&t, &[]).await;
            let without = http_get(addr_off, "/__test/slow?ms=0").await;
            assert!(
                without.starts_with("HTTP/1.1 404"),
                "test route must be absent without VOCUC_ENABLE_TEST_ROUTES=1, got {without:?}"
            );
            let (_on, addr_on) = spawn_serve(&t, &[("VOCUC_ENABLE_TEST_ROUTES", "1")]).await;
            let with = http_get(addr_on, "/__test/slow?ms=0").await;
            assert!(
                with.starts_with("HTTP/1.1 200"),
                "control: test route must answer with the opt-in, got {with:?}"
            );
        })
        .await;
    }

    /// `vocuc worker` runs due jobs: built-in jobs.cleanup deletes finished rows older than 7 days.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worker_runs_due_jobs() {
        run_with_timeout("cli::worker_runs_due_jobs", async {
            let t = TestDb::new().await;
            sqlx::query(
                "insert into platform.jobs (kind, payload, run_at, attempts, max_attempts, created_at, finished_at)
                 values ('acc.old', '{}'::jsonb, now() - interval '30 days', 1, 8,
                         now() - interval '30 days', now() - interval '8 days')",
            )
            .execute(t.db.pool())
            .await
            .unwrap();

            let child = Command::new(vocuc_bin())
                .arg("worker")
                .env("VOCUC_DATABASE_URL", url_with_db(&admin_url(), t.name()))
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn vocuc worker");
            let _worker = ChildGuard(Some(child));

            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let left: i64 = sqlx::query_scalar(
                    "select count(*) from platform.jobs where kind = 'acc.old'",
                )
                .fetch_one(t.db.pool())
                .await
                .unwrap();
                if left == 0 {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "worker did not run jobs.cleanup within 20 s ({left} old rows left)"
                );
                // pack-lint: allow-sleep polling loop bounded by a 20 s deadline, not synchronisation
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
    }

    /// Missing configuration: `serve` and `worker` exit 1 (the report path), not 0 and not the usage code 2.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bad_config_exits_1() {
        run_with_timeout("cli::bad_config_exits_1", async {
            for mode in ["serve", "worker"] {
                let out = Command::new(vocuc_bin())
                    .arg(mode)
                    .env_clear()
                    .output()
                    .expect("run vocuc");
                assert_eq!(
                    out.status.code(),
                    Some(1),
                    "vocuc {mode} without configuration must exit 1; stderr={}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
        })
        .await;
    }

    /// A database with some but not all known migrations is pending, not current.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn check_detects_partial_migrations() {
        run_with_timeout("cli::check_detects_partial_migrations", async {
            let t = TestDb::new().await;
            sqlx::query("delete from _sqlx_migrations where version = 2")
                .execute(t.db.pool())
                .await
                .unwrap();
            let out = Command::new(vocuc_bin())
                .arg("check")
                .env("VOCUC_DATABASE_URL", url_with_db(&admin_url(), t.name()))
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .output()
                .expect("run vocuc check");
            assert_eq!(
                out.status.code(),
                Some(1),
                "check must fail when migration 2 is missing; stdout={} stderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("pending migrations"),
                "stderr must say pending migrations"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn graceful_shutdown_finishes_request() {
        run_with_timeout("cli::graceful_shutdown_finishes_request", async {
            let t = TestDb::new().await;
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            drop(listener);

            let child = Command::new(vocuc_bin())
                .arg("serve")
                .env("VOCUC_BIND", addr.to_string())
                .env("VOCUC_DATABASE_URL", url_with_db(&admin_url(), t.name()))
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .env("VOCUC_ENABLE_TEST_ROUTES", "1")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn vocuc serve");
            let pid = child.id();
            let mut guard = ChildGuard(Some(child));

            // Wait for server to start serving /health.
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok(mut s) = TcpStream::connect(addr).await {
                    let req = format!(
                        "GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
                    );
                    if s.write_all(req.as_bytes()).await.is_ok() {
                        let mut resp = String::new();
                        let _ = s.read_to_string(&mut resp).await;
                        if resp.contains("200 OK") {
                            break;
                        }
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "vocuc serve did not become ready on {addr}"
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }

            // Start an in-flight slow request (800 ms).
            let req_task = tokio::spawn(async move {
                let mut s = TcpStream::connect(addr).await.unwrap();
                let req = format!(
                    "GET /__test/slow?ms=800 HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
                );
                s.write_all(req.as_bytes()).await.unwrap();
                let mut buf = String::new();
                s.read_to_string(&mut buf).await.unwrap();
                buf
            });

            // Wait briefly so the server accepts and enters the slow handler.
            tokio::time::sleep(Duration::from_millis(150)).await;

            // Send SIGTERM to the vocuc process.
            let sig = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status()
                .expect("send SIGTERM");
            assert!(sig.success(), "kill -TERM {pid} failed");

            let raw_resp = tokio::time::timeout(Duration::from_secs(10), req_task)
                .await
                .expect("in-flight request must finish before shutdown timeout")
                .unwrap();
            assert!(
                raw_resp.contains("200 OK") && raw_resp.contains("\"ok\""),
                "expected completed 200 JSON response, got: {raw_resp:?}"
            );

            let mut proc_child = guard.0.take().unwrap();
            let exit_status = tokio::task::spawn_blocking(move || {
                let wait_deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    if let Some(st) = proc_child.try_wait().unwrap() {
                        return st;
                    }
                    if Instant::now() >= wait_deadline {
                        let _ = proc_child.kill();
                        panic!("vocuc did not exit within 10 s after SIGTERM");
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            })
            .await
            .unwrap();
            assert!(
                exit_status.success(),
                "expected exit code 0 after graceful shutdown, got {exit_status}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn check_detects_pending_migrations() {
        run_with_timeout("cli::check_detects_pending_migrations", async {
            let admin = admin_url();
            let nanos = Timestamp::now().as_offset().unix_timestamp_nanos() % 1_000_000;
            let db_name = format!("vocuc_chk_{}_{nanos}", std::process::id());
            let mut conn = PgConnection::connect(&admin).await.unwrap();
            sqlx::query(&format!("create database {db_name}"))
                .execute(&mut conn)
                .await
                .unwrap();
            conn.close().await.unwrap();
            let _db_guard = TempDbGuard {
                name: db_name.clone(),
                admin: admin.clone(),
            };
            let db_url = url_with_db(&admin, &db_name);

            // 1. Unmigrated DB -> vocuc check exits 1.
            let out_pending = Command::new(vocuc_bin())
                .arg("check")
                .env("VOCUC_DATABASE_URL", &db_url)
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .output()
                .expect("run vocuc check (pending)");
            assert!(
                !out_pending.status.success(),
                "vocuc check must fail when migrations are pending (stdout={}, stderr={})",
                String::from_utf8_lossy(&out_pending.stdout),
                String::from_utf8_lossy(&out_pending.stderr)
            );

            // 2. Run vocuc migrate, then vocuc check exits 0.
            let out_mig = Command::new(vocuc_bin())
                .arg("migrate")
                .env("VOCUC_DATABASE_URL", &db_url)
                .env("VOCUC_DATABASE_MIGRATOR_URL", &db_url)
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .output()
                .expect("run vocuc migrate");
            assert!(
                out_mig.status.success(),
                "vocuc migrate failed: stderr={}",
                String::from_utf8_lossy(&out_mig.stderr)
            );
            let out_ok = Command::new(vocuc_bin())
                .arg("check")
                .env("VOCUC_DATABASE_URL", &db_url)
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .output()
                .expect("run vocuc check (migrated)");
            assert!(
                out_ok.status.success(),
                "vocuc check must succeed after migrate: stderr={}",
                String::from_utf8_lossy(&out_ok.stderr)
            );

            // Ensure direct migrate() is also idempotent (no unused import warning).
            let report = migrate(&db_url).await.unwrap();
            assert!(report.applied.is_empty(), "migrations already applied");

            // 3. Unreachable DB -> vocuc check exits 1.
            let out_down = Command::new(vocuc_bin())
                .arg("check")
                .env("VOCUC_DATABASE_URL", "postgres://app:pw@127.0.0.1:1/vocuc")
                .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
                .output()
                .expect("run vocuc check (db down)");
            assert!(
                !out_down.status.success(),
                "vocuc check must fail when DB is unreachable"
            );
        })
        .await;
    }

    #[test]
    fn openapi_matches_committed() {
        let out = Command::new(vocuc_bin())
            .arg("openapi")
            .env_remove("VOCUC_DATABASE_URL")
            .env_remove("VOCUC_PUBLIC_ORIGIN")
            .output()
            .expect("run vocuc openapi");
        assert!(
            out.status.success(),
            "vocuc openapi failed: stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let generated: Value =
            serde_json::from_slice(&out.stdout).expect("vocuc openapi outputs valid JSON");
        assert!(
            generated["openapi"]
                .as_str()
                .unwrap_or("")
                .starts_with("3.1"),
            "expected OpenAPI 3.1, got {:?}",
            generated["openapi"]
        );
        assert_eq!(generated["info"]["title"], "Tiểu Thuyết Vô Cực API");
        assert!(
            !generated["info"]["version"]
                .as_str()
                .unwrap_or("")
                .is_empty()
        );
        assert!(
            generated["paths"].get("/__test/slow").is_none(),
            "test routes must never appear in OpenAPI"
        );

        let committed_path = repo_root().join("backend/openapi.json");
        let committed_raw = std::fs::read_to_string(&committed_path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", committed_path.display()));
        let committed: Value =
            serde_json::from_str(&committed_raw).expect("valid committed openapi.json");
        assert_eq!(
            generated, committed,
            "vocuc openapi output must equal backend/openapi.json"
        );
    }
}
