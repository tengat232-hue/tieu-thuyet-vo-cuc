//! Acceptance tests for M0-31 (`POST /api/v1/reads`, viewer keys, flush runtime).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-31/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::future::Future;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use kernel::{Actor, CapabilitySet, ChapterId, DeviceKey, RequestId, StoryId, SystemClock, UserId};
use platform::http::ClientIp;
use platform::testing::TestDb;
use platform::{AppState, Config, Db, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const REQ_ID: &str = "acc-m0-31-req-1";
const PUBLIC_ORIGIN: &str = "https://thuvienvocuc.example";
static RUNTIME_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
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

fn test_config(db_url: &str, flush_secs: u64) -> Config {
    let map = HashMap::from([
        ("VOCUC_DATABASE_URL".to_owned(), db_url.to_owned()),
        ("VOCUC_PUBLIC_ORIGIN".to_owned(), PUBLIC_ORIGIN.to_owned()),
        ("VOCUC_STATS_FLUSH_SECS".to_owned(), flush_secs.to_string()),
    ]);
    Config::from_map(&map).expect("valid test config")
}

fn build_state(db: Db, db_url: &str, flush_secs: u64) -> AppState {
    let registry = Registry::build(&[stats::module()]).expect("stats registry");
    AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(test_config(db_url, flush_secs)),
        clock: Arc::new(SystemClock),
        registry: Arc::new(registry),
    }
}

async fn inject_ctx(mut req: Request, next: Next) -> Response {
    req.extensions_mut().insert(RequestId(REQ_ID.to_owned()));
    if req.extensions().get::<ClientIp>().is_none() {
        req.extensions_mut()
            .insert(ClientIp("203.0.113.42".parse().unwrap()));
    }
    next.run(req).await
}

fn build_app(state: AppState) -> Router {
    let api = (stats::module().routes)(Router::new());
    Router::new()
        .nest("/api/v1", api)
        .layer(middleware::from_fn(inject_ctx))
        .with_state(state)
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

#[allow(clippy::too_many_arguments)]
async fn post_beacon(
    app: Router,
    body: String,
    content_type: &str,
    origin: Option<&str>,
    cookie: Option<&str>,
    ip: &str,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/v1/reads")
        .header(header::CONTENT_TYPE, content_type)
        .extension(ClientIp(ip.parse().expect("valid ip")));
    if let Some(o) = origin {
        builder = builder.header(header::ORIGIN, o);
    }
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    let req = builder.body(Body::from(body)).unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, bytes)
}

fn beacon_json(chapter_id: ChapterId, ms: i64, scroll_pct: i64) -> String {
    json!({
        "chapterId": chapter_id.as_uuid(),
        "ms": ms,
        "scrollPct": scroll_pct,
    })
    .to_string()
}

fn dev_cookie(value: &str) -> String {
    format!("vc_dev={value}")
}

fn rand_cookie() -> String {
    URL_SAFE_NO_PAD.encode(Uuid::now_v7().as_bytes())
}

async fn seed_chapter(conn: &mut PgConnection, chapter_id: ChapterId) {
    let author = UserId::new();
    let story = StoryId::new();
    let slug = format!("st-{}", Uuid::now_v7().simple());
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(author)
        .bind(format!("pen-{}", Uuid::now_v7().simple()))
        .execute(&mut *conn)
        .await
        .expect("insert author");
    sqlx::query(
        "insert into catalog.stories ( \
            id, slug, author_id, title, synopsis, review_state, progress, \
            published_chapter_count, word_count, last_chapter_at \
        ) values ($1, $2, $3, 'T', 'S', 'approved', 'ongoing', 1, 10, now())",
    )
    .bind(story)
    .bind(slug)
    .bind(author)
    .execute(&mut *conn)
    .await
    .expect("insert story");
    sqlx::query(
        "insert into catalog.chapters ( \
            id, story_id, number, draft_order, title, state, published_at, word_count \
        ) values ($1, $2, 1, 1, 'Ch 1', 'published', now(), 10)",
    )
    .bind(chapter_id.as_uuid())
    .bind(story)
    .execute(conn)
    .await
    .expect("insert chapter");
}

async fn flush_via_cancel(state: AppState) {
    let def = stats::module()
        .background
        .iter()
        .find(|b| b.name == "stats.flush")
        .expect("stats.flush background task");
    let token = CancellationToken::new();
    let task = tokio::spawn((def.run)(state, token.clone()));
    token.cancel();
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("stats.flush shutdown timed out")
        .expect("stats.flush joined");
}

async fn chapter_reads(db: &Db, chapter_id: ChapterId) -> i64 {
    sqlx::query_scalar(
        "select coalesce(sum(reads), 0)::bigint from stats.chapter_stats_daily \
         where chapter_id = $1",
    )
    .bind(chapter_id.as_uuid())
    .fetch_one(db.pool())
    .await
    .expect("sum chapter reads")
}

async fn ensure_today_partitions(db: &Db) {
    let today = stats::api::vietnam_day(kernel::Timestamp::now());
    stats::api::ensure_partitions(db, today)
        .await
        .expect("ensure partitions");
}

mod reads {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn valid_204_no_db_query() {
        run_with_timeout("reads::valid_204_no_db_query", async {
            let def = stats::module();
            assert!(def.error_codes.contains(&"stats.bad_beacon"));
            assert!(def.error_codes.contains(&"stats.bad_origin"));
            assert!(def.background.iter().any(|b| b.name == "stats.flush"));

            let openapi_path = repo_root().join("backend/openapi.json");
            let doc: Value = serde_json::from_str(
                &std::fs::read_to_string(&openapi_path).expect("read openapi.json"),
            )
            .expect("valid openapi.json");
            let op = &doc["paths"]["/api/v1/reads"]["post"];
            assert!(op["responses"]["204"].is_object());
            assert!(op["responses"]["403"].is_object());
            assert!(op["responses"]["413"].is_object());
            assert!(op["responses"]["422"].is_object());

            let mod_doc: Value =
                serde_json::to_value((def.openapi)()).expect("serialize module openapi");
            let mod_op = &mod_doc["paths"]["/api/v1/reads"]["post"];
            assert!(mod_op["responses"]["204"].is_object());
            assert!(mod_op["responses"]["403"].is_object());
            assert!(mod_op["responses"]["413"].is_object());
            assert!(mod_op["responses"]["422"].is_object());

            let t = TestDb::new().await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state);
            // Drop DB so any SQL query would fail (proves beacon never hits Postgres).
            drop(t);

            let cookie = dev_cookie(&rand_cookie());
            let body = beacon_json(ChapterId::new(), 15_000, 75);
            let (s0, _, b0) = post_beacon(
                app.clone(),
                body.clone(),
                "application/json",
                Some(PUBLIC_ORIGIN),
                Some(&cookie),
                "203.0.113.10",
            )
            .await;
            assert_eq!(s0, StatusCode::NO_CONTENT);
            assert!(b0.is_empty());

            let mut samples = Vec::with_capacity(15);
            for _ in 0..15 {
                let start = Instant::now();
                let (status, _, _) = post_beacon(
                    app.clone(),
                    beacon_json(ChapterId::new(), 10_000, 50),
                    "application/json",
                    Some(PUBLIC_ORIGIN),
                    Some(&cookie),
                    "203.0.113.10",
                )
                .await;
                samples.push(start.elapsed());
                assert_eq!(status, StatusCode::NO_CONTENT);
            }
            samples.sort();
            let median = samples[samples.len() / 2];
            assert!(
                median < Duration::from_millis(5),
                "median beacon latency too slow: {median:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sets_device_cookie_once() {
        run_with_timeout("reads::sets_device_cookie_once", async {
            let t = TestDb::new().await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state);
            let body = beacon_json(ChapterId::new(), 5_000, 20);

            let (s1, h1, _) = post_beacon(
                app.clone(),
                body.clone(),
                "application/json",
                None,
                None,
                "203.0.113.1",
            )
            .await;
            assert_eq!(s1, StatusCode::NO_CONTENT);
            let set_cookie = h1
                .get(header::SET_COOKIE)
                .expect("missing Set-Cookie when vc_dev absent")
                .to_str()
                .expect("utf8 Set-Cookie");
            assert!(set_cookie.starts_with("vc_dev="), "got {set_cookie}");
            assert!(set_cookie.contains("HttpOnly"), "got {set_cookie}");
            assert!(set_cookie.contains("Secure"), "got {set_cookie}");
            assert!(set_cookie.contains("SameSite=Lax"), "got {set_cookie}");
            assert!(
                set_cookie.contains("Path=/api/v1/reads"),
                "got {set_cookie}"
            );
            assert!(set_cookie.contains("Max-Age=34560000"), "got {set_cookie}");
            let pair = set_cookie.split(';').next().unwrap();
            let val = pair.strip_prefix("vc_dev=").unwrap();
            let raw = URL_SAFE_NO_PAD
                .decode(val)
                .expect("vc_dev must be base64url no-pad");
            assert_eq!(raw.len(), 16, "vc_dev must decode to 16 bytes");

            let (s2, h2, _) = post_beacon(
                app,
                body,
                "application/json",
                None,
                Some(pair),
                "203.0.113.1",
            )
            .await;
            assert_eq!(s2, StatusCode::NO_CONTENT);
            assert!(
                h2.get(header::SET_COOKIE).is_none(),
                "existing vc_dev must not be overwritten"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn same_device_same_key() {
        run_with_timeout("reads::same_device_same_key", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let ch = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_chapter(&mut conn, ch).await;
            drop(conn);

            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state.clone());
            let cookie = dev_cookie(&rand_cookie());

            for ip in ["203.0.113.10", "203.0.113.200", "::ffff:203.0.113.57"] {
                let (status, _, _) = post_beacon(
                    app.clone(),
                    beacon_json(ch, 5_000, 60),
                    "application/json",
                    None,
                    Some(&cookie),
                    ip,
                )
                .await;
                assert_eq!(status, StatusCode::NO_CONTENT);
            }
            flush_via_cancel(state).await;
            assert_eq!(chapter_reads(&t.db, ch).await, 1);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn different_prefix_different_key() {
        run_with_timeout("reads::different_prefix_different_key", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let ch = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_chapter(&mut conn, ch).await;
            drop(conn);

            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state.clone());
            let cookie = dev_cookie(&rand_cookie());

            for ip in ["203.0.113.10", "203.0.114.10"] {
                let (status, _, _) = post_beacon(
                    app.clone(),
                    beacon_json(ch, 5_000, 60),
                    "application/json",
                    None,
                    Some(&cookie),
                    ip,
                )
                .await;
                assert_eq!(status, StatusCode::NO_CONTENT);
            }
            flush_via_cancel(state).await;
            assert_eq!(chapter_reads(&t.db, ch).await, 2);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn malformed_422() {
        run_with_timeout("reads::malformed_422", async {
            let t = TestDb::new().await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state);
            let cookie = dev_cookie(&rand_cookie());

            // Valid boundaries must succeed.
            for (ms, pct) in [(0, 0), (86_400_000, 100)] {
                let (status, _, _) = post_beacon(
                    app.clone(),
                    beacon_json(ChapterId::new(), ms, pct),
                    "application/json",
                    None,
                    Some(&cookie),
                    "203.0.113.10",
                )
                .await;
                assert_eq!(status, StatusCode::NO_CONTENT, "ms={ms} pct={pct}");
            }

            let bad_bodies = [
                "{not-json".to_owned(),
                json!({ "ms": 100, "scrollPct": 50 }).to_string(),
                json!({ "chapterId": "bad-uuid", "ms": 100, "scrollPct": 50 }).to_string(),
                beacon_json(ChapterId::new(), -1, 50),
                beacon_json(ChapterId::new(), 86_400_001, 50),
                beacon_json(ChapterId::new(), 100, -1),
                beacon_json(ChapterId::new(), 100, 101),
            ];
            for body in bad_bodies {
                let (status, _, bytes) = post_beacon(
                    app.clone(),
                    body.clone(),
                    "application/json",
                    None,
                    Some(&cookie),
                    "203.0.113.10",
                )
                .await;
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "body={body}");
                let parsed: Value = serde_json::from_slice(&bytes).expect("JSON error");
                assert_eq!(parsed["error"]["code"], "stats.bad_beacon");
                assert_eq!(parsed["error"]["requestId"], REQ_ID);
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn oversize_413() {
        run_with_timeout("reads::oversize_413", async {
            let t = TestDb::new().await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state);
            let cookie = dev_cookie(&rand_cookie());

            let base = beacon_json(ChapterId::new(), 100, 50);
            let exact = format!("{base}{}", " ".repeat(1024 - base.len()));
            assert_eq!(exact.len(), 1024);
            let (s_ok, _, _) = post_beacon(
                app.clone(),
                exact,
                "application/json",
                None,
                Some(&cookie),
                "203.0.113.10",
            )
            .await;
            assert_eq!(s_ok, StatusCode::NO_CONTENT);

            let too_big = format!("{base}{}", " ".repeat(1025 - base.len()));
            assert_eq!(too_big.len(), 1025);
            let (s_big, _, _) = post_beacon(
                app,
                too_big,
                "application/json",
                None,
                Some(&cookie),
                "203.0.113.10",
            )
            .await;
            assert_eq!(s_big, StatusCode::PAYLOAD_TOO_LARGE);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn foreign_origin_403() {
        run_with_timeout("reads::foreign_origin_403", async {
            let t = TestDb::new().await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state);
            let cookie = dev_cookie(&rand_cookie());

            let (s_bad, _, bytes) = post_beacon(
                app.clone(),
                beacon_json(ChapterId::new(), 100, 50),
                "application/json",
                Some("https://evil.example"),
                Some(&cookie),
                "203.0.113.10",
            )
            .await;
            assert_eq!(s_bad, StatusCode::FORBIDDEN);
            let parsed: Value = serde_json::from_slice(&bytes).expect("JSON error");
            assert_eq!(parsed["error"]["code"], "stats.bad_origin");
            assert_eq!(parsed["error"]["requestId"], REQ_ID);

            let (s_ok, _, _) = post_beacon(
                app,
                beacon_json(ChapterId::new(), 100, 50),
                "application/json",
                Some(PUBLIC_ORIGIN),
                Some(&cookie),
                "203.0.113.10",
            )
            .await;
            assert_eq!(s_ok, StatusCode::NO_CONTENT);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn text_plain_accepted() {
        run_with_timeout("reads::text_plain_accepted", async {
            let t = TestDb::new().await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state);
            let (status, _, _) = post_beacon(
                app,
                beacon_json(ChapterId::new(), 5_000, 80),
                "text/plain;charset=UTF-8",
                Some(PUBLIC_ORIGIN),
                Some(&dev_cookie(&rand_cookie())),
                "203.0.113.10",
            )
            .await;
            assert_eq!(status, StatusCode::NO_CONTENT);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unknown_chapter_still_204() {
        run_with_timeout("reads::unknown_chapter_still_204", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let unknown = ChapterId::new();
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state.clone());
            let (status, _, _) = post_beacon(
                app,
                beacon_json(unknown, 5_000, 80),
                "application/json",
                None,
                Some(&dev_cookie(&rand_cookie())),
                "203.0.113.10",
            )
            .await;
            assert_eq!(status, StatusCode::NO_CONTENT);
            flush_via_cancel(state).await;
            assert_eq!(chapter_reads(&t.db, unknown).await, 0);
        })
        .await;
    }
}

mod runtime {
    use super::*;

    fn start_flush(state: AppState) -> (CancellationToken, tokio::task::JoinHandle<()>) {
        let def = stats::module()
            .background
            .iter()
            .find(|b| b.name == "stats.flush")
            .expect("stats.flush background task");
        let token = CancellationToken::new();
        let task = tokio::spawn((def.run)(state, token.clone()));
        (token, task)
    }

    async fn stop(token: CancellationToken, task: tokio::task::JoinHandle<()>) {
        token.cancel();
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("stats.flush stop timed out")
            .expect("stats.flush joined");
    }

    async fn read(app: &Router, chapter: ChapterId, cookie: &str) {
        let (status, _, _) = post_beacon(
            app.clone(),
            beacon_json(chapter, 5_000, 90),
            "application/json",
            None,
            Some(cookie),
            "203.0.113.88",
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    async fn wait_for_reads(db: &Db, chapter: ChapterId, expected: i64) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let reads = chapter_reads(db, chapter).await;
            if reads == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected} reads, got {reads}"
            );
            // pack-lint: allow-sleep polling chapter_stats_daily with 10s deadline
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn new_chapter(db: &Db) -> ChapterId {
        let chapter = ChapterId::new();
        let mut conn = db.pool().acquire().await.unwrap();
        seed_chapter(&mut conn, chapter).await;
        chapter
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn start_creates_partitions() {
        run_with_timeout("runtime::start_creates_partitions", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            let ch = new_chapter(&t.db).await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 1);
            let app = build_app(state.clone());
            let (token, task) = start_flush(state);
            read(&app, ch, &dev_cookie(&rand_cookie())).await;
            wait_for_reads(&t.db, ch, 1).await;
            stop(token, task).await;
            assert_eq!(chapter_reads(&t.db, ch).await, 1);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_flush_is_retried() {
        run_with_timeout("runtime::failed_flush_is_retried", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let ch = new_chapter(&t.db).await;
            // The last statement of the flush fails, after rows were already inserted.
            sqlx::query("alter table stats.story_stats_daily rename to acc_away")
                .execute(t.db.pool())
                .await
                .unwrap();
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 1);
            let app = build_app(state.clone());
            let (token, task) = start_flush(state);
            let first = dev_cookie(&rand_cookie());
            read(&app, ch, &first).await;
            // This reader never comes back: only the kept batch can still count the read.
            read(&app, ch, &dev_cookie(&rand_cookie())).await;
            // pack-lint: allow-sleep at least two flush intervals must fail
            tokio::time::sleep(Duration::from_millis(2_500)).await;
            read(&app, ch, &first).await;
            read(&app, ch, &dev_cookie(&rand_cookie())).await;
            assert_eq!(chapter_reads(&t.db, ch).await, 0);
            sqlx::query("alter table stats.acc_away rename to story_stats_daily")
                .execute(t.db.pool())
                .await
                .unwrap();
            wait_for_reads(&t.db, ch, 3).await;
            stop(token, task).await;
            assert_eq!(chapter_reads(&t.db, ch).await, 3, "each read counts once");
        })
        .await;
    }

    #[derive(Clone, Default)]
    struct LogBuffer(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for LogBuffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn old_entries_dropped_and_logged() {
        run_with_timeout("runtime::old_entries_dropped_and_logged", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let log = LogBuffer::default();
            let writer = log.clone();
            tracing_subscriber::fmt()
                .json()
                .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
                .with_writer(move || writer.clone())
                .init();
            let t = TestDb::new().await;
            let ch = new_chapter(&t.db).await;
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 1);
            let mut old = state.clone();
            let four_days_ago =
                kernel::Timestamp::now().as_offset() - Duration::from_secs(4 * 86_400);
            old.clock = Arc::new(kernel::FixedClock::new(
                serde_json::from_value(json!(
                    four_days_ago
                        .format(&time::format_description::well_known::Rfc3339)
                        .unwrap()
                ))
                .unwrap(),
            ));
            for _ in 0..3 {
                read(&build_app(old.clone()), ch, &dev_cookie(&rand_cookie())).await;
            }
            read(&build_app(state.clone()), ch, &dev_cookie(&rand_cookie())).await;
            let (token, task) = start_flush(state.clone());
            wait_for_reads(&t.db, ch, 1).await;
            stop(token, task).await;

            // The last flush cannot be tried again: what it loses is reported.
            sqlx::query("alter table stats.story_stats_daily rename to acc_away")
                .execute(t.db.pool())
                .await
                .unwrap();
            for _ in 0..2 {
                read(&build_app(state.clone()), ch, &dev_cookie(&rand_cookie())).await;
            }
            let (token, task) = start_flush(state);
            stop(token, task).await;

            let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
            let dropped: Vec<i64> = text
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter_map(|line| line["fields"]["dropped"].as_i64())
                .collect();
            assert_eq!(
                dropped,
                vec![3, 2],
                "one warning for each flush that lost reads: {text}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn flush_on_shutdown() {
        run_with_timeout("runtime::flush_on_shutdown", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let ch = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_chapter(&mut conn, ch).await;
            drop(conn);

            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 60);
            let app = build_app(state.clone());
            let (status, _, _) = post_beacon(
                app,
                beacon_json(ch, 5_000, 50),
                "application/json",
                None,
                Some(&dev_cookie(&rand_cookie())),
                "203.0.113.55",
            )
            .await;
            assert_eq!(status, StatusCode::NO_CONTENT);

            flush_via_cancel(state).await;
            assert_eq!(chapter_reads(&t.db, ch).await, 1);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn periodic_flush_60s() {
        run_with_timeout("runtime::periodic_flush_60s", async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let ch = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_chapter(&mut conn, ch).await;
            drop(conn);

            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 1);
            let app = build_app(state.clone());
            let def = stats::module()
                .background
                .iter()
                .find(|b| b.name == "stats.flush")
                .expect("stats.flush background task");
            let token = CancellationToken::new();
            let task = tokio::spawn((def.run)(state, token.clone()));

            let (status, _, _) = post_beacon(
                app,
                beacon_json(ch, 5_000, 50),
                "application/json",
                None,
                Some(&dev_cookie(&rand_cookie())),
                "203.0.113.66",
            )
            .await;
            assert_eq!(status, StatusCode::NO_CONTENT);

            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if chapter_reads(&t.db, ch).await == 1 {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "periodic flush (1s interval) did not persist read"
                );
                // pack-lint: allow-sleep polling chapter_stats_daily with 5s deadline
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            token.cancel();
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .expect("stats.flush stop timed out")
                .expect("stats.flush joined");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cap_triggers_immediate_flush() {
        let fut = async {
            let _guard = RUNTIME_LOCK.lock().await;
            let t = TestDb::new().await;
            ensure_today_partitions(&t.db).await;
            let ch = ChapterId::new();
            let mut conn = t.db.pool().acquire().await.unwrap();
            seed_chapter(&mut conn, ch).await;
            drop(conn);

            // Long interval ensures only cap-triggered notify can flush.
            let state = build_state(t.db.clone(), &url_with_db(&admin_url(), t.name()), 3600);
            flush_via_cancel(state.clone()).await;

            let app = build_app(state.clone());
            let def = stats::module()
                .background
                .iter()
                .find(|b| b.name == "stats.flush")
                .expect("stats.flush background task");
            let token = CancellationToken::new();
            let task = tokio::spawn((def.run)(state, token.clone()));

            let body = axum::body::Bytes::from(beacon_json(ch, 5_000, 50));
            let ct = axum::http::HeaderValue::from_static("application/json");
            let ip = ClientIp("203.0.113.77".parse().unwrap());
            let send_one = |i: u64| {
                let app = app.clone();
                let body = body.clone();
                let ct = ct.clone();
                async move {
                    let mut raw = [0u8; 16];
                    raw[..8].copy_from_slice(&0xCA01_u64.to_le_bytes());
                    raw[8..16].copy_from_slice(&i.to_le_bytes());
                    let cookie = format!("vc_dev={}", URL_SAFE_NO_PAD.encode(raw));
                    let req = Request::builder()
                        .method("POST")
                        .uri("/api/v1/reads")
                        .header(header::CONTENT_TYPE, ct)
                        .header(header::COOKIE, cookie)
                        .extension(ip)
                        .body(Body::from(body))
                        .unwrap();
                    app.oneshot(req).await.unwrap().status()
                }
            };

            for i in 0u64..50 {
                assert_eq!(send_one(i).await, StatusCode::NO_CONTENT);
            }
            // pack-lint: allow-sleep verify cap has not triggered an early flush
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert_eq!(
                chapter_reads(&t.db, ch).await,
                0,
                "flush must not fire before aggregator cap is reached"
            );

            let cap = stats::api::MAX_PENDING_ENTRIES as u64;
            for i in 50..=(cap + 100) {
                assert_eq!(send_one(i).await, StatusCode::NO_CONTENT);
            }

            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                let reads = chapter_reads(&t.db, ch).await;
                if reads >= 199_000 {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "cap-triggered flush did not persist batch (last reads={reads})"
                );
                // pack-lint: allow-sleep polling chapter_stats_daily with 15s deadline
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            token.cancel();
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .expect("stats.flush stop timed out")
                .expect("stats.flush joined");
        };
        tokio::time::timeout(Duration::from_secs(120), fut)
            .await
            .expect("runtime::cap_triggers_immediate_flush timed out after 120s");
    }
}

mod viewer {
    use super::*;

    #[test]
    fn vectors() {
        let path = repo_root().join("testdata/vectors/stats.viewer_key.json");
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let doc: Value = serde_json::from_str(&raw).expect("valid vectors JSON");

        for case in doc["cases"].as_array().expect("cases array") {
            let name = case["name"].as_str().unwrap();
            let dev_uuid = Uuid::parse_str(case["device"].as_str().unwrap()).unwrap();
            let ip: IpAddr = case["ip"].as_str().unwrap().parse().unwrap();
            let expected = hex::decode(case["expected_hex"].as_str().unwrap()).unwrap();
            let actor = Actor::Guest {
                device: Some(DeviceKey(*dev_uuid.as_bytes())),
            };
            let got = stats::api::viewer_key(&actor, ip);
            assert_eq!(got.0.as_slice(), expected.as_slice(), "case {name}");
        }

        for ucase in doc["user_cases"].as_array().expect("user_cases array") {
            let uid =
                UserId::from_uuid(Uuid::parse_str(ucase["user_id"].as_str().unwrap()).unwrap());
            let expected = hex::decode(ucase["expected_hex"].as_str().unwrap()).unwrap();
            let actor = Actor::User {
                id: uid,
                roles: Vec::new(),
                capabilities: CapabilitySet::default(),
                verified: true,
                mfa_at: None,
                is_owner: false,
            };
            let got = stats::api::viewer_key(&actor, "203.0.113.1".parse().unwrap());
            assert_eq!(got.0.as_slice(), expected.as_slice(), "user_case {uid}");
        }
    }
}
