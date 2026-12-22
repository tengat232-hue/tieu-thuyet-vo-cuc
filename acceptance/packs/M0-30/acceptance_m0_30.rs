//! Acceptance tests for M0-30 (platform: PageRevalidator port, Next.js adapter, fake).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-30/` and checks
//! that every test below runs and passes.
//!
//! Required in `backend/crates/platform/Cargo.toml` [dev-dependencies]:
//! `platform = { path = ".", features = ["testing"] }`, kernel, serde_json,
//! tokio (features: macros, rt, rt-multi-thread, net, io-util, sync, time),
//! tracing, tracing-subscriber, url, uuid, wiremock.
#![allow(clippy::pedantic)]

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernel::{CacheTag, ChapterId, StoryId};
use platform::ports::{
    Call, FakeRevalidator, NextJsRevalidator, PageRevalidator, PortError, WarmReport,
};
use platform::{Config, Ports, Secret};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tracing_subscriber::fmt::MakeWriter;
use url::Url;
use uuid::Uuid;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_TIMEOUT: Duration = Duration::from_secs(45);
const SECRET_VALUE: &str = "acc-super-secret-revalidate-token-9f8e7d";

async fn run_with_timeout<F>(name: &str, limit: Duration, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(limit, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {limit:?}"));
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone, Default)]
struct BufWriter(Arc<Mutex<Vec<u8>>>);

impl BufWriter {
    fn contents(&self) -> String {
        let bytes = self.0.lock().unwrap().clone();
        String::from_utf8_lossy(&bytes).into_owned()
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

impl<'a> MakeWriter<'a> for BufWriter {
    type Writer = BufGuard;

    fn make_writer(&'a self) -> Self::Writer {
        BufGuard(self.0.clone())
    }
}

fn config_with(extra: &[(&str, &str)]) -> Config {
    let mut map = HashMap::new();
    map.insert(
        "VOCUC_DATABASE_URL".to_owned(),
        "postgres://app:pw@127.0.0.1:5432/vocuc".to_owned(),
    );
    map.insert(
        "VOCUC_PUBLIC_ORIGIN".to_owned(),
        "https://thuvienvocuc.example".to_owned(),
    );
    for &(k, v) in extra {
        map.insert((*k).to_owned(), (*v).to_owned());
    }
    Config::from_map(&map).expect("valid test config")
}

fn make_revalidator(server: &MockServer, secret: &str) -> NextJsRevalidator {
    let reval_url = Url::parse(&format!("{}/api/revalidate", server.uri())).unwrap();
    let warm_url = Url::parse(&server.uri()).unwrap();
    NextJsRevalidator::new(reval_url, Secret::new(secret.to_owned()), Some(warm_url))
}

fn sample_tags() -> Vec<CacheTag> {
    let story_id = StoryId::from_uuid(Uuid::nil());
    let chapter_id = ChapterId::from_uuid(Uuid::max());
    vec![
        CacheTag::Story(story_id),
        CacheTag::Chapter(chapter_id),
        CacheTag::StoryChapters(story_id),
        CacheTag::Home,
        CacheTag::Latest,
    ]
}

async fn count_requests(server: &MockServer) -> usize {
    server.received_requests().await.unwrap_or_default().len()
}

mod revalidator {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sends_bearer_and_tags() {
        run_with_timeout("revalidator::sends_bearer_and_tags", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            let tags = sample_tags();
            let expected_tags: Vec<String> = tags.iter().map(ToString::to_string).collect();

            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .and(header(
                    "authorization",
                    format!("Bearer {SECRET_VALUE}").as_str(),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "revalidated": 5
                })))
                .expect(1)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            let n = rev.revalidate(&tags).await.expect("revalidate succeeds");
            assert_eq!(n, 5);

            let reqs = server.received_requests().await.unwrap();
            assert_eq!(reqs.len(), 1);
            let body: serde_json::Value = serde_json::from_slice(&reqs[0].body).expect("json body");
            assert_eq!(body, json!({ "tags": expected_tags }));
            let ct = reqs[0]
                .headers
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                ct.starts_with("application/json"),
                "expected application/json content-type, got {ct:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn parses_count() {
        run_with_timeout("revalidator::parses_count", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            let tags = vec![CacheTag::Home, CacheTag::Latest];

            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "revalidated": 2
                })))
                .expect(1)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            assert_eq!(rev.revalidate(&tags).await.unwrap(), 2);

            let server_zero = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "revalidated": 0
                })))
                .expect(1)
                .mount(&server_zero)
                .await;

            let rev_zero = make_revalidator(&server_zero, SECRET_VALUE);
            assert_eq!(rev_zero.revalidate(&tags).await.unwrap(), 0);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn empty_tags_no_request() {
        run_with_timeout("revalidator::empty_tags_no_request", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(ResponseTemplate::new(200))
                .expect(0)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            assert_eq!(rev.revalidate(&[]).await.unwrap(), 0);
            assert_eq!(count_requests(&server).await, 0);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalid_json_unavailable() {
        run_with_timeout(
            "revalidator::invalid_json_unavailable",
            TEST_TIMEOUT,
            async {
                let server = MockServer::start().await;
                Mock::given(method("POST"))
                    .and(path("/api/revalidate"))
                    .respond_with(ResponseTemplate::new(200).set_body_string("not-json"))
                    .mount(&server)
                    .await;

                let rev = make_revalidator(&server, SECRET_VALUE);
                let err = rev
                    .revalidate(&[CacheTag::Home])
                    .await
                    .expect_err("invalid JSON must fail");
                assert!(
                    matches!(err, PortError::Unavailable(_)),
                    "expected Unavailable, got {err:?}"
                );

                let server_missing = MockServer::start().await;
                Mock::given(method("POST"))
                    .and(path("/api/revalidate"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ok": true })))
                    .mount(&server_missing)
                    .await;

                let rev_missing = make_revalidator(&server_missing, SECRET_VALUE);
                let err = rev_missing
                    .revalidate(&[CacheTag::Home])
                    .await
                    .expect_err("missing revalidated field must fail");
                assert!(
                    matches!(err, PortError::Unavailable(_)),
                    "expected Unavailable, got {err:?}"
                );
            },
        )
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn retries_5xx_then_unavailable() {
        run_with_timeout(
            "revalidator::retries_5xx_then_unavailable",
            TEST_TIMEOUT,
            async {
                let server = MockServer::start().await;
                Mock::given(method("POST"))
                    .and(path("/api/revalidate"))
                    .respond_with(ResponseTemplate::new(503).set_body_string("down"))
                    .expect(3)
                    .mount(&server)
                    .await;

                let rev = make_revalidator(&server, SECRET_VALUE);
                let err = rev
                    .revalidate(&[CacheTag::Home])
                    .await
                    .expect_err("503 x3 must fail");
                assert!(
                    matches!(err, PortError::Unavailable(_)),
                    "expected Unavailable after 503 retries, got {err:?}"
                );
                assert_eq!(count_requests(&server).await, 3);
            },
        )
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn retries_5xx_then_succeeds() {
        run_with_timeout(
            "revalidator::retries_5xx_then_succeeds",
            TEST_TIMEOUT,
            async {
                let server = MockServer::start().await;
                Mock::given(method("POST"))
                    .and(path("/api/revalidate"))
                    .respond_with(ResponseTemplate::new(502))
                    .up_to_n_times(2)
                    .mount(&server)
                    .await;
                Mock::given(method("POST"))
                    .and(path("/api/revalidate"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                        "revalidated": 2
                    })))
                    .expect(1)
                    .mount(&server)
                    .await;

                let rev = make_revalidator(&server, SECRET_VALUE);
                let n = rev
                    .revalidate(&[CacheTag::Home, CacheTag::Latest])
                    .await
                    .expect("3rd attempt succeeds");
                assert_eq!(n, 2);
                assert_eq!(count_requests(&server).await, 3);
            },
        )
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn retries_timeout_then_unavailable() {
        run_with_timeout(
            "revalidator::retries_timeout_then_unavailable",
            RETRY_TIMEOUT,
            async {
                let server = MockServer::start().await;
                Mock::given(method("POST"))
                    .and(path("/api/revalidate"))
                    .respond_with(
                        ResponseTemplate::new(200)
                            .set_delay(Duration::from_secs(6))
                            .set_body_json(json!({ "revalidated": 1 })),
                    )
                    .expect(3)
                    .mount(&server)
                    .await;

                let rev = make_revalidator(&server, SECRET_VALUE);
                let started = Instant::now();
                let err = rev
                    .revalidate(&[CacheTag::Home])
                    .await
                    .expect_err("3 timeouts must fail");
                let elapsed = started.elapsed();

                assert!(
                    matches!(err, PortError::Unavailable(_)),
                    "expected Unavailable after timeouts, got {err:?}"
                );
                assert_eq!(count_requests(&server).await, 3);
                assert!(
                    elapsed >= Duration::from_secs(14) && elapsed < Duration::from_secs(30),
                    "expected ~15 s (3 x 5 s timeout + brief backoff), got {elapsed:?}"
                );
            },
        )
        .await;
    }

    /// Spec M0-30 retry pause: the first retry waits at least 100 ms, the second at least 200 ms.
    /// The upper bound is loose (1 s) so a slow shared machine cannot make the test flaky.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn retries_are_paused() {
        run_with_timeout("revalidator::retries_are_paused", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            let arrivals = Arc::new(Mutex::new(Vec::<Instant>::new()));
            let seen = arrivals.clone();
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(move |_req: &wiremock::Request| {
                    seen.lock().unwrap().push(Instant::now());
                    ResponseTemplate::new(503)
                })
                .expect(3)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            let err = rev
                .revalidate(&[CacheTag::Home])
                .await
                .expect_err("503 x3 must fail");
            assert!(matches!(err, PortError::Unavailable(_)), "got {err:?}");

            let times = arrivals.lock().unwrap().clone();
            assert_eq!(times.len(), 3, "exactly 3 attempts (1 + 2 retries)");
            let gap1 = times[1].duration_since(times[0]);
            let gap2 = times[2].duration_since(times[1]);
            assert!(
                (Duration::from_millis(100)..Duration::from_secs(1)).contains(&gap1),
                "first retry must wait 100 ms, waited {gap1:?}"
            );
            assert!(
                (Duration::from_millis(200)..Duration::from_secs(1)).contains(&gap2),
                "second retry must wait 200 ms, waited {gap2:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rejected_401_no_retry() {
        run_with_timeout("revalidator::rejected_401_no_retry", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(ResponseTemplate::new(401).set_body_json(json!({
                    "error": "unauthorized"
                })))
                .expect(1)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            let err = rev
                .revalidate(&[CacheTag::Home])
                .await
                .expect_err("401 must fail");
            assert_eq!(err, PortError::Rejected(401));
            assert_eq!(count_requests(&server).await, 1);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rejected_422_no_retry() {
        run_with_timeout("revalidator::rejected_422_no_retry", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(ResponseTemplate::new(422).set_body_json(json!({
                    "error": "invalid_tags"
                })))
                .expect(1)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            let err = rev
                .revalidate(&[CacheTag::Home])
                .await
                .expect_err("422 must fail");
            assert_eq!(err, PortError::Rejected(422));
            assert_eq!(count_requests(&server).await, 1);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn warm_concurrency_max_4() {
        run_with_timeout("revalidator::warm_concurrency_max_4", TEST_TIMEOUT, async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let in_flight = Arc::new(AtomicUsize::new(0));
            let max_in_flight = Arc::new(AtomicUsize::new(0));
            let seen_paths = Arc::new(Mutex::new(Vec::<String>::new()));

            let inf = in_flight.clone();
            let max_inf = max_in_flight.clone();
            let seen = seen_paths.clone();
            let _server = AbortOnDrop(tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let inf = inf.clone();
                    let max_inf = max_inf.clone();
                    let seen = seen.clone();
                    tokio::spawn(async move {
                        let mut buf = [0_u8; 2048];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req_line = String::from_utf8_lossy(&buf[..n]);
                        let req_path = req_line
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("")
                            .to_owned();
                        seen.lock().unwrap().push(req_path);

                        let cur = inf.fetch_add(1, Ordering::SeqCst) + 1;
                        max_inf.fetch_max(cur, Ordering::SeqCst);
                        // pack-lint: allow-sleep simulated upstream latency, not synchronisation
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        inf.fetch_sub(1, Ordering::SeqCst);

                        let resp =
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                        let _ = sock.write_all(resp).await;
                    });
                }
            }));

            let paths: Vec<String> = (0..12).map(|i| format!("/truyen/story-{i}")).collect();
            let rev = NextJsRevalidator::new(
                Url::parse(&format!("http://{addr}/api/revalidate")).unwrap(),
                Secret::new(SECRET_VALUE.to_owned()),
                Some(Url::parse(&format!("http://{addr}/")).unwrap()),
            );

            let started = Instant::now();
            let report = rev.warm(&paths).await.expect("warm succeeds");
            let elapsed = started.elapsed();

            assert_eq!(report.ok, 12);
            assert!(report.failed.is_empty(), "failed={:?}", report.failed);

            let seen_set: HashSet<String> = seen_paths.lock().unwrap().iter().cloned().collect();
            let expected_set: HashSet<String> = paths.iter().cloned().collect();
            assert_eq!(
                seen_set, expected_set,
                "every path must be fetched exactly once without double slash"
            );

            let peak = max_in_flight.load(Ordering::SeqCst);
            assert!(
                (2..=4).contains(&peak),
                "expected concurrency in 2..=4, got peak={peak}"
            );
            assert!(
                elapsed < Duration::from_millis(1200),
                "expected concurrent warming (~450 ms), got {elapsed:?}"
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn warm_reports_failures() {
        run_with_timeout("revalidator::warm_reports_failures", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/truyen/ok-1"))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/truyen/missing"))
                .respond_with(ResponseTemplate::new(404))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/truyen/err"))
                .respond_with(ResponseTemplate::new(500))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/"))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&server)
                .await;

            let rev = make_revalidator(&server, SECRET_VALUE);
            let paths = vec![
                "/truyen/ok-1".to_owned(),
                "/truyen/missing".to_owned(),
                "/truyen/err".to_owned(),
                "/".to_owned(),
            ];
            let report = rev.warm(&paths).await.expect("warm returns report");
            assert_eq!(report.ok, 2);
            let failed: HashSet<(String, u16)> = report.failed.into_iter().collect();
            let expected: HashSet<(String, u16)> = [
                ("/truyen/missing".to_owned(), 404),
                ("/truyen/err".to_owned(), 500),
            ]
            .into_iter()
            .collect();
            assert_eq!(failed, expected);

            // When warm_base_url is unset, warm is a no-op returning default report.
            let rev_no_warm = NextJsRevalidator::new(
                Url::parse(&format!("{}/api/revalidate", server.uri())).unwrap(),
                Secret::new(SECRET_VALUE.to_owned()),
                None,
            );
            assert_eq!(
                rev_no_warm.warm(&paths).await.unwrap(),
                WarmReport::default()
            );
        })
        .await;
    }

    #[test]
    fn secret_not_in_debug() {
        let writer = BufWriter::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(writer.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .finish();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        tracing::subscriber::with_default(subscriber, || {
            rt.block_on(run_with_timeout(
                "revalidator::secret_not_in_debug",
                TEST_TIMEOUT,
                async {
                    let server = MockServer::start().await;
                    Mock::given(method("POST"))
                        .and(path("/api/revalidate"))
                        .respond_with(ResponseTemplate::new(401))
                        .mount(&server)
                        .await;

                    let rev = make_revalidator(&server, SECRET_VALUE);
                    let dbg = format!("{rev:?}");
                    assert!(
                        !dbg.contains(SECRET_VALUE),
                        "Debug output leaked secret: {dbg}"
                    );

                    let err = rev
                        .revalidate(&[CacheTag::Home])
                        .await
                        .expect_err("401 returns Rejected");
                    assert!(!format!("{err:?}").contains(SECRET_VALUE));
                    assert!(!format!("{err}").contains(SECRET_VALUE));

                    let server_503 = MockServer::start().await;
                    Mock::given(method("POST"))
                        .and(path("/api/revalidate"))
                        .respond_with(ResponseTemplate::new(503))
                        .mount(&server_503)
                        .await;
                    let rev_503 = make_revalidator(&server_503, SECRET_VALUE);
                    let err_503 = rev_503
                        .revalidate(&[CacheTag::Home])
                        .await
                        .expect_err("503 returns Unavailable");
                    assert!(!format!("{err_503:?}").contains(SECRET_VALUE));
                    assert!(!format!("{err_503}").contains(SECRET_VALUE));
                },
            ));
        });

        let logs = writer.contents();
        assert!(
            !logs.contains(SECRET_VALUE),
            "tracing logs leaked secret: {logs}"
        );
    }
}

mod ports {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn noop_when_unconfigured() {
        run_with_timeout("ports::noop_when_unconfigured", TEST_TIMEOUT, async {
            let default_ports = Ports::default();
            assert_eq!(
                default_ports
                    .page_revalidator
                    .revalidate(&[CacheTag::Home])
                    .await
                    .unwrap(),
                0
            );

            let cfg = config_with(&[]);
            let ports = Ports::from_config(&cfg);
            assert_eq!(
                ports
                    .page_revalidator
                    .revalidate(&[CacheTag::Home])
                    .await
                    .unwrap(),
                0
            );
            assert_eq!(
                ports
                    .page_revalidator
                    .warm(&["/truyen/x".to_owned()])
                    .await
                    .unwrap(),
                WarmReport::default()
            );

            // URL set without secret must also fall back to Noop (no HTTP request).
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .respond_with(ResponseTemplate::new(200))
                .expect(0)
                .mount(&server)
                .await;
            let reval_url = format!("{}/api/revalidate", server.uri());
            let cfg_no_secret = config_with(&[("VOCUC_REVALIDATE_URL", &reval_url)]);
            let ports_no_secret = Ports::from_config(&cfg_no_secret);
            assert_eq!(
                ports_no_secret
                    .page_revalidator
                    .revalidate(&[CacheTag::Home])
                    .await
                    .unwrap(),
                0
            );
            assert_eq!(count_requests(&server).await, 0);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nextjs_when_configured() {
        run_with_timeout("ports::nextjs_when_configured", TEST_TIMEOUT, async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/api/revalidate"))
                .and(header(
                    "authorization",
                    format!("Bearer {SECRET_VALUE}").as_str(),
                ))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "revalidated": 1
                })))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/truyen/demo"))
                .respond_with(ResponseTemplate::new(200))
                .expect(1)
                .mount(&server)
                .await;

            let reval_url = format!("{}/api/revalidate", server.uri());
            let warm_url = server.uri();
            let cfg = config_with(&[
                ("VOCUC_REVALIDATE_URL", &reval_url),
                ("VOCUC_REVALIDATE_SECRET", SECRET_VALUE),
                ("VOCUC_WARM_BASE_URL", &warm_url),
            ]);
            let ports = Ports::from_config(&cfg);
            assert_eq!(
                ports
                    .page_revalidator
                    .revalidate(&[CacheTag::Home])
                    .await
                    .unwrap(),
                1
            );
            let report = ports
                .page_revalidator
                .warm(&["/truyen/demo".to_owned()])
                .await
                .unwrap();
            assert_eq!(
                report,
                WarmReport {
                    ok: 1,
                    failed: vec![]
                }
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fake_records_calls() {
        run_with_timeout("ports::fake_records_calls", TEST_TIMEOUT, async {
            let fake = FakeRevalidator::default();
            let tags = vec![CacheTag::Home, CacheTag::Latest];
            let paths = vec!["/truyen/a".to_owned(), "/".to_owned()];

            assert_eq!(fake.revalidate(&tags).await.unwrap(), 2);
            assert_eq!(
                fake.warm(&paths).await.unwrap(),
                WarmReport {
                    ok: 2,
                    failed: vec![]
                }
            );

            let recorded = fake.calls.lock().unwrap().clone();
            assert_eq!(recorded, vec![Call::Revalidate(tags), Call::Warm(paths)]);
        })
        .await;
    }
}
