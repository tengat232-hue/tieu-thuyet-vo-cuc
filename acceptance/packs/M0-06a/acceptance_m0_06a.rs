//! Acceptance tests for M0-06a (server faults: causes in the log, envelopes, shutdown).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-06a/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Extension;
use axum::http::{Request, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use http_body_util::BodyExt;
use kernel::{AppError, RequestId, SystemClock};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, ModuleDef, Ports, Registry};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;
use url::Url;

fn db_url(name: &str) -> String {
    let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    let mut url = Url::parse(&admin).unwrap();
    url.set_path(&format!("/{name}"));
    url.to_string()
}

fn config_map(db_url: &str) -> HashMap<String, String> {
    HashMap::from([
        ("VOCUC_DATABASE_URL".to_owned(), db_url.to_owned()),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://thuvienvocuc.example".to_owned(),
        ),
    ])
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// One subscriber for the whole test binary: tests find their lines by request ID.
fn log() -> &'static Log {
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(|| {
        let log = Log::default();
        tracing::subscriber::set_global_default(platform::json_subscriber("info", log.clone()))
            .expect("install the subscriber");
        log
    })
}

/// The whole log as text.
fn log_text() -> String {
    String::from_utf8_lossy(&log().0.lock().unwrap()).into_owned()
}

/// The ERROR events that carry this request ID.
fn errors_of(request_id: &str) -> Vec<Value> {
    log_text()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["level"] == "ERROR" && line["request_id"] == request_id)
        .collect()
}

fn app(db: Db, name: &str, modules: &[ModuleDef]) -> Router {
    let _ = log();
    let state = AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&config_map(&db_url(name))).expect("valid config")),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(modules).expect("registry")),
    };
    server::http::build_router(state, modules, test_routes())
}

/// Two levels of context, as a repository and a service would add them.
fn nested_error() -> AppError {
    AppError::internal(anyhow::anyhow!("o-dia-day").context("khong-ghi-duoc-chuong"))
}

fn test_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/__test/internal",
            get(|Extension(id): Extension<RequestId>| async move {
                server::error::error_response(&nested_error(), &id)
            }),
        )
        .route(
            "/__test/platform",
            get(|Extension(id): Extension<RequestId>| async move {
                platform::http::error_response(&nested_error(), &id)
            }),
        )
        .route(
            "/__test/invalid",
            get(|Extension(id): Extension<RequestId>| async move {
                let fields = BTreeMap::from([("title".to_owned(), "too_short")]);
                platform::http::error_response(&AppError::invalid("acc.invalid", fields), &id)
            }),
        )
        .route(
            "/__test/panic",
            get(|| async {
                if true {
                    panic!("hoang-loan");
                }
            }),
        )
        .route("/__test/echo", post(|body: Bytes| async move { body }))
}

async fn call(app: &Router, request: axum::http::request::Builder, body: Body) -> Response {
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn get_page(app: &Router, uri: &str, id: &str) -> Response {
    let request = Request::builder().uri(uri).header("x-request-id", id);
    call(app, request, Body::empty()).await
}

/// Status and error envelope; every error must be JSON and repeat the request ID.
async fn envelope(response: Response, id: &str) -> (StatusCode, Value, String) {
    let status = response.status();
    assert_eq!(response.headers()["x-request-id"], id);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let json: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{status} must have the JSON envelope, got {text:?}: {e}"));
    assert_eq!(json["error"]["requestId"], id);
    (status, json["error"].clone(), text)
}

mod faults {
    use super::*;

    #[tokio::test]
    async fn internal_error_is_logged_with_its_cause() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[]);
        for (uri, id) in [
            ("/__test/internal", "acc-06a-server"),
            ("/__test/platform", "acc-06a-platform"),
        ] {
            let (status, error, body) = envelope(get_page(&app, uri, id).await, id).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(error["code"], "internal.error");
            assert!(
                !body.contains("khong-ghi-duoc-chuong") && !body.contains("o-dia-day"),
                "the reader must not see the cause: {body}"
            );
            let lines = errors_of(id);
            assert_eq!(lines.len(), 1, "one ERROR event per failure: {lines:?}");
            assert_eq!(lines[0]["code"], "internal.error");
            assert_eq!(lines[0]["cause"], "khong-ghi-duoc-chuong: o-dia-day");
        }
    }

    #[tokio::test]
    async fn catalog_database_failure_is_logged() {
        let t = TestDb::new().await;
        sqlx::raw_sql(
            "alter table catalog.stories rename to stories_gone;
             alter table catalog.chapters rename to chapters_gone",
        )
        .execute(t.db.pool())
        .await
        .unwrap();
        let app = app(t.db.clone(), t.name(), &[catalog::module()]);
        for (uri, id) in [
            ("/api/v1/stories/truyen-a", "acc-06a-story"),
            ("/api/v1/stories/truyen-a/chapters/1", "acc-06a-chapter"),
        ] {
            let (status, _, body) = envelope(get_page(&app, uri, id).await, id).await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{uri}");
            assert!(!body.contains("does not exist"), "{body}");
            let lines = errors_of(id);
            assert_eq!(lines.len(), 1, "{uri}: {lines:?}");
            assert!(
                lines[0]["cause"]
                    .as_str()
                    .unwrap()
                    .contains("does not exist"),
                "{lines:?}"
            );
        }
    }

    /// PostgreSQL puts the refused row in the "detail" of the error. It can hold an
    /// e-mail address or a token, and the `Debug` form of the error prints it.
    #[tokio::test]
    async fn row_values_stay_out_of_the_log() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.unwrap();
        sqlx::raw_sql(
            "create table public.acc_06a (email text constraint acc_06a_key unique);
             insert into public.acc_06a values ('doc-gia@bi-mat.example')",
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        let refused = sqlx::query("insert into public.acc_06a values ('doc-gia@bi-mat.example')")
            .execute(&mut *conn)
            .await
            .unwrap_err();
        let _ = log();
        let id = RequestId("acc-06a-detail".to_owned());
        let _ = platform::http::error_response(&AppError::internal(refused.into()), &id);
        let lines = errors_of("acc-06a-detail");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0]["cause"].as_str().unwrap().contains("acc_06a_key"),
            "{lines:?}"
        );
        assert!(
            !log_text().contains("bi-mat.example"),
            "a stored value reached the log: {lines:?}"
        );
    }

    #[tokio::test]
    async fn panic_is_logged_with_the_request_id() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[]);
        let id = "acc-06a-panic";
        let (status, _, body) = envelope(get_page(&app, "/__test/panic", id).await, id).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!body.contains("hoang-loan"), "{body}");
        let lines = errors_of(id);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let cause = lines[0]["cause"].as_str().unwrap();
        assert!(
            cause.contains("panic") && cause.contains("hoang-loan"),
            "{lines:?}"
        );
    }

    #[tokio::test]
    async fn client_errors_are_not_logged_as_errors() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[]);
        for (uri, id, expected) in [
            ("/__test/invalid", "acc-06a-422", 422),
            ("/khong-co", "acc-06a-404", 404),
        ] {
            let (status, _, _) = envelope(get_page(&app, uri, id).await, id).await;
            assert_eq!(status.as_u16(), expected);
            assert_eq!(errors_of(id), Vec::<Value>::new(), "{uri}");
        }
    }
}

mod envelopes {
    use super::*;

    const LIMIT: usize = 65_536;

    #[tokio::test]
    async fn declared_oversize_body() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[]);
        let id = "acc-06a-declared";
        let post = |len: usize| {
            Request::builder()
                .method("POST")
                .uri("/__test/echo")
                .header("x-request-id", id)
                .header("content-length", len)
        };
        let ok = call(&app, post(LIMIT), Body::from(vec![b'a'; LIMIT])).await;
        assert_eq!(ok.status(), StatusCode::OK, "control: exactly the limit");
        let refused = call(&app, post(LIMIT + 1), Body::from(vec![b'a'; LIMIT + 1])).await;
        let (status, error, _) = envelope(refused, id).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error["code"], "server.body_too_large");
    }

    #[tokio::test]
    async fn streamed_oversize_body() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[]);
        let id = "acc-06a-streamed";
        let request = Request::builder()
            .method("POST")
            .uri("/__test/echo")
            .header("x-request-id", id);
        let refused = call(&app, request, Body::from(vec![b'a'; LIMIT + 1])).await;
        let (status, error, _) = envelope(refused, id).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(error["code"], "server.body_too_large");
    }

    #[tokio::test]
    async fn method_not_allowed() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[catalog::module()]);
        for (uri, id) in [
            ("/health", "acc-06a-405-health"),
            ("/api/v1/stories/truyen-a", "acc-06a-405-story"),
        ] {
            let request = Request::builder()
                .method("DELETE")
                .uri(uri)
                .header("origin", "https://thuvienvocuc.example")
                .header("cookie", "__Host-vc_csrf=acc-token")
                .header("x-csrf-token", "acc-token")
                .header("x-request-id", id);
            let response = call(&app, request, Body::empty()).await;
            let allow = response.headers().get("allow").cloned();
            assert!(
                allow.is_some_and(|v| v.to_str().unwrap().contains("GET")),
                "{uri}: a 405 names the allowed methods"
            );
            let (status, error, _) = envelope(response, id).await;
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
            assert_eq!(error["code"], "server.method_not_allowed");
        }
    }

    #[tokio::test]
    async fn undecodable_path() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[catalog::module()]);
        for (uri, id) in [
            ("/api/v1/stories/%FF", "acc-06a-400-story"),
            ("/api/v1/stories/%FF/chapters/1", "acc-06a-400-chapter"),
        ] {
            let (status, error, _) = envelope(get_page(&app, uri, id).await, id).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
            assert_eq!(error["code"], "server.bad_request", "{uri}");
        }
    }
}

mod logs {
    use super::*;

    #[tokio::test]
    async fn unknown_paths_are_not_logged() {
        let t = TestDb::new().await;
        let app = app(t.db.clone(), t.name(), &[catalog::module()]);
        for (uri, id) in [
            ("/dau-doc-mot", "acc-06a-path-1"),
            ("/api/v1/dau-doc-hai", "acc-06a-path-2"),
        ] {
            assert_eq!(
                get_page(&app, uri, id).await.status(),
                StatusCode::NOT_FOUND
            );
        }
        let known = get_page(&app, "/api/v1/stories/khong-co-truyen", "acc-06a-path-3").await;
        assert_eq!(known.status(), StatusCode::NOT_FOUND);
        let text = log_text();
        assert!(!text.contains("dau-doc"), "an unknown path is in the log");
        let route = |id: &str| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .find(|line| line["message"] == "request" && line["request_id"] == id)
                .unwrap_or_else(|| panic!("no request line for {id}"))["route"]
                .clone()
        };
        assert_eq!(route("acc-06a-path-1"), "<unmatched>");
        assert_eq!(route("acc-06a-path-2"), "<unmatched>");
        assert_eq!(route("acc-06a-path-3"), "/api/v1/stories/{slug}");
    }
}

mod config {
    use super::*;

    /// `EnvFilter` takes an unknown word for a module name, so `warning` silences the log.
    #[test]
    fn log_level_needs_a_level() {
        let with_level = |value: &str| {
            let mut map = config_map("postgres://u@localhost/x");
            map.insert("VOCUC_LOG_LEVEL".to_owned(), value.to_owned());
            Config::from_map(&map)
        };
        for good in [
            "error",
            "warn",
            "info",
            "debug",
            "trace",
            "off",
            "INFO",
            "info,sqlx=warn",
            "sqlx=warn,info",
            "warn,catalog::http=debug",
        ] {
            assert_eq!(with_level(good).expect(good).log_level, good);
        }
        for bad in [
            "warning",
            "infoo",
            "sqlx=warn",
            "info,warning",
            "info,sqlx=loud",
        ] {
            let error = with_level(bad)
                .err()
                .unwrap_or_else(|| panic!("{bad} was accepted"));
            assert_eq!(error.problems.len(), 1, "{error}");
            assert!(error.problems[0].contains("VOCUC_LOG_LEVEL"), "{error}");
            assert!(
                !error.to_string().contains(bad),
                "values are never printed: {error}"
            );
        }
        let map = config_map("postgres://u@localhost/x");
        assert_eq!(Config::from_map(&map).unwrap().log_level, "info");
    }
}

mod cli {
    use super::*;

    const PASSWORD: &str = "mat-khau-tuyet-mat";

    fn vocuc(args: &[&str], database_url: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vocuc"));
        command
            .args(args)
            .env("VOCUC_DATABASE_URL", database_url)
            .env_remove("VOCUC_DATABASE_MIGRATOR_URL")
            .env("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.example")
            .stdin(Stdio::null());
        command
    }

    async fn output(args: &'static [&'static str], database_url: &str) -> Output {
        let mut command = vocuc(args, database_url);
        tokio::task::spawn_blocking(move || command.output().expect("run vocuc"))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn commands_print_the_cause_without_the_password() {
        let port = {
            let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
            free.local_addr().unwrap().port()
        };
        let refused = format!("postgres://vocuc:{PASSWORD}@127.0.0.1:{port}/vocuc");
        let malformed = format!("postgres://vocuc:{PASSWORD}@127.0.0.1:khong-phai-so/vocuc");
        let commands: [&'static [&'static str]; 5] = [
            &["migrate"],
            &["check"],
            &["serve"],
            &["worker"],
            &["seed", "--test-data"],
        ];
        let run = |url: String, cause: &'static str| async move {
            let results =
                futures::future::join_all(commands.iter().map(|args| output(args, &url))).await;
            for (args, out) in commands.iter().zip(results) {
                let shown = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                assert_eq!(out.status.code(), Some(1), "{args:?}: {shown}");
                assert!(
                    String::from_utf8_lossy(&out.stderr)
                        .to_lowercase()
                        .contains(cause),
                    "{args:?} must print the cause ({cause}) on stderr: {shown}"
                );
                assert!(!shown.contains(PASSWORD), "{args:?} printed the password");
            }
        };
        run(refused, "refused").await;
        run(malformed, "port").await;
    }

    #[tokio::test]
    async fn failed_migration_prints_its_cause() {
        let t = TestDb::new().await;
        sqlx::query("update _sqlx_migrations set checksum = '\\x00' where version = 1")
            .execute(t.db.pool())
            .await
            .unwrap();
        let out = output(&["migrate"], &db_url(t.name())).await;
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains("migration 1") && stderr.contains("modified"),
            "{stderr}"
        );
    }

    /// Clients that connected but never finished a request must not keep the process
    /// until Docker kills it: the last read counts are saved after the drain (M0-31).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn open_connections_do_not_block_shutdown() {
        let t = TestDb::new().await;
        let addr = {
            let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
            free.local_addr().unwrap()
        };
        let mut server = tokio::process::Command::from({
            let mut command = vocuc(&["serve"], &db_url(t.name()));
            command
                .env("VOCUC_BIND", addr.to_string())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            command
        })
        .kill_on_drop(true)
        .spawn()
        .expect("spawn vocuc serve");
        let started = Instant::now();
        while !healthy(addr).await {
            assert!(started.elapsed() < Duration::from_secs(10), "no /health");
            // pack-lint: allow-sleep polling /health with a 10 s deadline
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let silent = TcpStream::connect(addr).await.unwrap();
        let mut half = TcpStream::connect(addr).await.unwrap();
        half.write_all(b"GET /health HTTP/1.1\r\nHost: x\r\n")
            .await
            .unwrap();
        // The server has accepted both when it answers a request sent after them.
        assert!(healthy(addr).await);

        let signalled = Instant::now();
        let pid = server.id().expect("running").to_string();
        let kill = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
        assert!(kill.success());
        let status = tokio::time::timeout(Duration::from_secs(14), server.wait())
            .await
            .expect("two open connections kept the process alive for more than 14 s")
            .unwrap();
        assert_eq!(status.code(), Some(0), "after {:?}", signalled.elapsed());
        drop((silent, half));
    }

    async fn healthy(addr: std::net::SocketAddr) -> bool {
        let Ok(mut stream) = TcpStream::connect(addr).await else {
            return false;
        };
        let request = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        let mut answer = String::new();
        stream.write_all(request.as_bytes()).await.is_ok()
            && stream.read_to_string(&mut answer).await.is_ok()
            && answer.starts_with("HTTP/1.1 200")
    }
}
