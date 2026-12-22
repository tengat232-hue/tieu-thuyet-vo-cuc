//! Acceptance tests for M0-09 (`GET /api/v1/stories/{slug}/chapters/{number}`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-09/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use http_body_util::BodyExt;
use kernel::{ChapterId, RequestId, StoryId, SystemClock, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const REQ_ID: &str = "acc-m0-09-req-1";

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

fn test_config(db_url: &str) -> Config {
    let map = HashMap::from([
        ("VOCUC_DATABASE_URL".to_owned(), db_url.to_owned()),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://thuvienvocuc.example".to_owned(),
        ),
    ]);
    Config::from_map(&map).expect("valid test config")
}

async fn inject_request_id(mut req: Request, next: Next) -> Response {
    req.extensions_mut().insert(RequestId(REQ_ID.to_owned()));
    next.run(req).await
}

fn build_app(db: Db, db_url: &str) -> Router {
    let registry = Registry::build(&[catalog::module()]).expect("catalog module builds");
    let state = AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(test_config(db_url)),
        clock: Arc::new(SystemClock),
        registry: Arc::new(registry),
    };
    let api = (catalog::module().routes)(Router::new());
    Router::new()
        .nest("/api/v1", api)
        .layer(middleware::from_fn(inject_request_id))
        .with_state(state)
}

async fn run_with_timeout<F>(name: &str, fut: F)
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(TEST_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| panic!("{name} timed out after {TEST_TIMEOUT:?}"));
}

async fn get_json(app: Router, path: &str) -> (StatusCode, HeaderMap, Value) {
    let req = Request::builder().uri(path).body(Body::empty()).unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|e| panic!("expected JSON ({status}) for {path}, got {bytes:?}: {e}"));
    (status, headers, body)
}

fn ts(unix_secs: i64) -> Timestamp {
    Timestamp::from_offset(OffsetDateTime::from_unix_timestamp(unix_secs).unwrap())
}

fn cache_control(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
}

fn sample_doc(text: &str) -> Value {
    json!({
        "version": 1,
        "blocks": [
            {
                "id": "p1",
                "type": "paragraph",
                "text": text,
                "marks": [{ "mark": "bold", "start": 0, "end": 6 }]
            }
        ]
    })
}

async fn seed_author(conn: &mut PgConnection, user_id: UserId, pen_name: &str) {
    sqlx::query(
        "insert into catalog.author_profiles (user_id, pen_name) \
         values ($1, $2) on conflict (user_id) do nothing",
    )
    .bind(user_id)
    .bind(pen_name)
    .execute(conn)
    .await
    .expect("insert author");
}

#[allow(clippy::too_many_arguments)]
async fn seed_story(
    conn: &mut PgConnection,
    id: StoryId,
    slug: &str,
    author_id: UserId,
    title: &str,
    review_state: &str,
    published_chapter_count: i32,
    deleted_at: Option<Timestamp>,
) {
    sqlx::query(
        "insert into catalog.stories ( \
            id, slug, author_id, title, synopsis, review_state, progress, \
            published_chapter_count, word_count, last_chapter_at, deleted_at \
        ) values ( \
            $1, $2, $3, $4, 'Synopsis', $5::catalog.review_state, 'ongoing', \
            $6, 300, now(), $7 \
        )",
    )
    .bind(id)
    .bind(slug)
    .bind(author_id)
    .bind(title)
    .bind(review_state)
    .bind(published_chapter_count)
    .bind(deleted_at.map(|t| t.as_offset()))
    .execute(conn)
    .await
    .expect("insert story");
}

#[allow(clippy::too_many_arguments)]
async fn seed_chapter(
    conn: &mut PgConnection,
    chapter_id: ChapterId,
    story_id: StoryId,
    author_id: UserId,
    number: Option<i32>,
    title: &str,
    state: &str,
    published_at: Option<Timestamp>,
    word_count: i32,
    content: &Value,
) {
    let rev_id = Uuid::now_v7();
    sqlx::query(
        "insert into catalog.chapters ( \
            id, story_id, number, draft_order, title, state, published_at, word_count \
        ) values ( \
            $1, $2, $3, coalesce($3, 99), $4, $5::catalog.chapter_state, $6, $7 \
        )",
    )
    .bind(chapter_id.as_uuid())
    .bind(story_id)
    .bind(number)
    .bind(title)
    .bind(state)
    .bind(published_at.map(|t| t.as_offset()))
    .bind(word_count)
    .execute(&mut *conn)
    .await
    .expect("insert chapter");

    sqlx::query(
        "insert into catalog.chapter_revisions ( \
            id, chapter_id, revision_no, content, word_count, created_by \
        ) values ($1, $2, 1, $3, $4, $5)",
    )
    .bind(rev_id)
    .bind(chapter_id.as_uuid())
    .bind(content)
    .bind(word_count)
    .bind(author_id)
    .execute(&mut *conn)
    .await
    .expect("insert revision");

    sqlx::query("update catalog.chapters set current_revision_id = $1 where id = $2")
        .bind(rev_id)
        .bind(chapter_id.as_uuid())
        .execute(conn)
        .await
        .expect("set current_revision_id");
}

async fn spawn_pg_counting_proxy(target: String, queries: Arc<AtomicUsize>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind counting proxy");
    let port = listener.local_addr().expect("proxy addr").port();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let target = target.clone();
            let queries = Arc::clone(&queries);
            tokio::spawn(async move {
                let Ok(mut upstream) = TcpStream::connect(&target).await else {
                    return;
                };
                // Handle optional SSLRequest, then forward StartupMessage.
                loop {
                    let mut len_buf = [0u8; 4];
                    if client.read_exact(&mut len_buf).await.is_err() {
                        return;
                    }
                    let total_len = u32::from_be_bytes(len_buf) as usize;
                    if total_len < 4 {
                        return;
                    }
                    let mut rest = vec![0u8; total_len - 4];
                    if client.read_exact(&mut rest).await.is_err() {
                        return;
                    }
                    if total_len == 8 && rest == [4, 210, 22, 47] {
                        if client.write_all(b"N").await.is_err() {
                            return;
                        }
                        continue;
                    }
                    if upstream.write_all(&len_buf).await.is_err()
                        || upstream.write_all(&rest).await.is_err()
                    {
                        return;
                    }
                    break;
                }
                let (mut cr, mut cw) = client.into_split();
                let (mut ur, mut uw) = upstream.into_split();
                let s2c = tokio::spawn(async move {
                    let _ = tokio::io::copy(&mut ur, &mut cw).await;
                });
                let mut tag = [0u8; 1];
                let mut len_buf = [0u8; 4];
                loop {
                    match cr.read(&mut tag).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if cr.read_exact(&mut len_buf).await.is_err() {
                        break;
                    }
                    let msg_len = u32::from_be_bytes(len_buf) as usize;
                    if msg_len < 4 {
                        break;
                    }
                    if tag[0] == b'E' || (tag[0] == b'Q' && msg_len > 5) {
                        queries.fetch_add(1, Ordering::SeqCst);
                    }
                    if uw.write_all(&tag).await.is_err() || uw.write_all(&len_buf).await.is_err() {
                        break;
                    }
                    let mut payload = (&mut cr).take((msg_len - 4) as u64);
                    if tokio::io::copy(&mut payload, &mut uw).await.is_err() {
                        break;
                    }
                }
                let _ = uw.shutdown().await;
                let _ = s2c.await;
            });
        }
    });
    port
}

mod http {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_200_shape() {
        run_with_timeout("http::chapter_200_shape", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id =
                UserId::from_uuid(Uuid::parse_str("01930000-0000-7000-8000-000000000001").unwrap());
            let story_id = StoryId::from_uuid(
                Uuid::parse_str("01930000-0000-7000-8000-000000000002").unwrap(),
            );
            let ch1 = ChapterId::from_uuid(
                Uuid::parse_str("01930000-0000-7000-8000-000000000011").unwrap(),
            );
            let ch2 = ChapterId::from_uuid(
                Uuid::parse_str("01930000-0000-7000-8000-000000000012").unwrap(),
            );
            let ch3 = ChapterId::from_uuid(
                Uuid::parse_str("01930000-0000-7000-8000-000000000013").unwrap(),
            );
            let ch_draft = ChapterId::from_uuid(
                Uuid::parse_str("01930000-0000-7000-8000-000000000014").unwrap(),
            );
            let doc2 = sample_doc("Chương hai mở ra.");
            let t1 = ts(1_700_000_000);
            let t2 = ts(1_700_003_600);
            let t3 = ts(1_700_007_200);

            seed_author(&mut conn, author_id, "Vô Cực Tác Giả").await;
            seed_story(
                &mut conn,
                story_id,
                "kiem-ton-vo-cuc",
                author_id,
                "Kiếm Tôn Vô Cực",
                "approved",
                3,
                None,
            )
            .await;
            let d1 = sample_doc("Khởi đầu.");
            seed_chapter(
                &mut conn,
                ch1,
                story_id,
                author_id,
                Some(1),
                "Chương 1",
                "published",
                Some(t1),
                100,
                &d1,
            )
            .await;
            seed_chapter(
                &mut conn,
                ch2,
                story_id,
                author_id,
                Some(2),
                "Chương 2: Bí cảnh",
                "published",
                Some(t2),
                200,
                &doc2,
            )
            .await;
            let d3 = sample_doc("Hồi kết.");
            seed_chapter(
                &mut conn,
                ch3,
                story_id,
                author_id,
                Some(3),
                "Chương 3",
                "published",
                Some(t3),
                150,
                &d3,
            )
            .await;
            seed_chapter(
                &mut conn,
                ch_draft,
                story_id,
                author_id,
                None,
                "Bản nháp",
                "draft",
                None,
                50,
                &d3,
            )
            .await;

            let app = build_app(t.db.clone(), &url_with_db(&admin_url(), t.name()));
            let (status, headers, body) =
                get_json(app.clone(), "/api/v1/stories/kiem-ton-vo-cuc/chapters/2").await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(
                cache_control(&headers),
                Some("public, s-maxage=60, stale-while-revalidate=300")
            );
            let expected = json!({
                "id": "01930000-0000-7000-8000-000000000012",
                "storyId": "01930000-0000-7000-8000-000000000002",
                "storySlug": "kiem-ton-vo-cuc",
                "storyTitle": "Kiếm Tôn Vô Cực",
                "number": 2,
                "title": "Chương 2: Bí cảnh",
                "publishedAt": "2023-11-14T23:13:20Z",
                "wordCount": 200,
                "content": doc2,
                "prev": 1,
                "next": 3
            });
            assert_eq!(body, expected);

            let (s1, _, b1) =
                get_json(app.clone(), "/api/v1/stories/kiem-ton-vo-cuc/chapters/1").await;
            assert_eq!(s1, StatusCode::OK);
            assert!(b1["prev"].is_null());
            assert_eq!(b1["next"], 2);

            let (s3, _, b3) = get_json(app, "/api/v1/stories/kiem-ton-vo-cuc/chapters/3").await;
            assert_eq!(s3, StatusCode::OK);
            assert_eq!(b3["prev"], 2);
            assert!(b3["next"].is_null());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_404_draft() {
        run_with_timeout("http::chapter_404_draft", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id = UserId::new();
            let story_id = StoryId::new();
            let doc = sample_doc("Nội dung.");
            seed_author(&mut conn, author_id, "Author").await;
            seed_story(
                &mut conn,
                story_id,
                "draft-story",
                author_id,
                "Draft Story",
                "approved",
                1,
                None,
            )
            .await;
            seed_chapter(
                &mut conn,
                ChapterId::new(),
                story_id,
                author_id,
                Some(1),
                "Published",
                "published",
                Some(ts(1_700_000_000)),
                100,
                &doc,
            )
            .await;
            seed_chapter(
                &mut conn,
                ChapterId::new(),
                story_id,
                author_id,
                Some(2),
                "Draft",
                "draft",
                None,
                50,
                &doc,
            )
            .await;

            let app = build_app(t.db.clone(), &url_with_db(&admin_url(), t.name()));
            let (status, headers, body) =
                get_json(app, "/api/v1/stories/draft-story/chapters/2").await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(body["error"]["code"], "catalog.chapter_not_found");
            assert_eq!(body["error"]["requestId"], REQ_ID);
            assert!(body["error"].get("fields").is_none());
            assert_eq!(cache_control(&headers), Some("public, s-maxage=30"));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_404_hidden_story() {
        run_with_timeout("http::chapter_404_hidden_story", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id = UserId::new();
            let doc = sample_doc("Hidden.");
            seed_author(&mut conn, author_id, "Author").await;

            for (slug, state, pub_cnt, deleted) in [
                ("hidden-one", "hidden", 1, None),
                ("rejected-one", "rejected", 1, None),
                ("pending-one", "pending_review", 1, None),
                ("deleted-one", "approved", 1, Some(ts(1_700_000_000))),
            ] {
                let sid = StoryId::new();
                seed_story(
                    &mut conn, sid, slug, author_id, slug, state, pub_cnt, deleted,
                )
                .await;
                seed_chapter(
                    &mut conn,
                    ChapterId::new(),
                    sid,
                    author_id,
                    Some(1),
                    "Ch 1",
                    "published",
                    Some(ts(1_700_000_000)),
                    100,
                    &doc,
                )
                .await;
                let app = build_app(t.db.clone(), &url_with_db(&admin_url(), t.name()));
                let (status, headers, body) =
                    get_json(app, &format!("/api/v1/stories/{slug}/chapters/1")).await;
                assert_eq!(status, StatusCode::NOT_FOUND, "{slug} must return 404");
                assert_eq!(body["error"]["code"], "catalog.story_not_found");
                assert_eq!(body["error"]["requestId"], REQ_ID);
                assert_eq!(cache_control(&headers), Some("public, s-maxage=30"));
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_404_unknown_number() {
        run_with_timeout("http::chapter_404_unknown_number", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id = UserId::new();
            let story_id = StoryId::new();
            let doc = sample_doc("Only one.");
            seed_author(&mut conn, author_id, "Author").await;
            seed_story(
                &mut conn,
                story_id,
                "single-ch",
                author_id,
                "Single",
                "approved",
                1,
                None,
            )
            .await;
            seed_chapter(
                &mut conn,
                ChapterId::new(),
                story_id,
                author_id,
                Some(1),
                "Ch 1",
                "published",
                Some(ts(1_700_000_000)),
                100,
                &doc,
            )
            .await;

            let app = build_app(t.db.clone(), &url_with_db(&admin_url(), t.name()));
            let (status, headers, body) =
                get_json(app, "/api/v1/stories/single-ch/chapters/99").await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(body["error"]["code"], "catalog.chapter_not_found");
            assert_eq!(body["error"]["requestId"], REQ_ID);
            assert_eq!(cache_control(&headers), Some("public, s-maxage=30"));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_422_bad_number() {
        run_with_timeout("http::chapter_422_bad_number", async {
            let t = TestDb::new().await;
            let app = build_app(t.db.clone(), &url_with_db(&admin_url(), t.name()));

            // Boundary valid numbers and slugs reach the DB and return 404 (not 422).
            let max_slug = "a".repeat(80);
            for (slug, valid) in [
                ("valid-slug", "1"),
                ("story-1", "100000"),
                (max_slug.as_str(), "1"),
            ] {
                let (status, _, body) = get_json(
                    app.clone(),
                    &format!("/api/v1/stories/{slug}/chapters/{valid}"),
                )
                .await;
                assert_eq!(status, StatusCode::NOT_FOUND, "valid {slug}/{valid}");
                assert_eq!(body["error"]["code"], "catalog.story_not_found");
            }

            // Drop DB so any query fails (proves 422 never touches PostgreSQL).
            drop(t);

            for bad_num in ["0", "-1", "100001", "abc", "1.5", "+1"] {
                let (status, headers, body) = get_json(
                    app.clone(),
                    &format!("/api/v1/stories/valid-slug/chapters/{bad_num}"),
                )
                .await;
                assert_eq!(
                    status,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "bad number {bad_num}"
                );
                assert_eq!(body["error"]["code"], "catalog.bad_chapter_number");
                assert_eq!(body["error"]["requestId"], REQ_ID);
                assert!(body["error"]["fields"].get("number").is_some());
                let cc = cache_control(&headers).unwrap_or("");
                assert!(
                    !cc.contains("s-maxage=60") && !cc.contains("s-maxage=30"),
                    "422 must not carry success/404 cache header, got {cc}"
                );
            }

            for bad_slug in ["Bad_Slug", "a".repeat(81).as_str()] {
                let (status, _, body) = get_json(
                    app.clone(),
                    &format!("/api/v1/stories/{bad_slug}/chapters/1"),
                )
                .await;
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "bad {bad_slug}");
                assert_eq!(body["error"]["code"], "catalog.bad_slug");
                assert!(body["error"]["fields"].get("slug").is_some());
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_max_two_queries() {
        run_with_timeout("http::chapter_max_two_queries", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id = UserId::new();
            let story_id = StoryId::new();
            let doc = sample_doc("Query count check.");
            seed_author(&mut conn, author_id, "Author").await;
            seed_story(
                &mut conn,
                story_id,
                "counted-story",
                author_id,
                "Counted",
                "approved",
                1,
                None,
            )
            .await;
            seed_chapter(
                &mut conn,
                ChapterId::new(),
                story_id,
                author_id,
                Some(1),
                "Ch 1",
                "published",
                Some(ts(1_700_000_000)),
                100,
                &doc,
            )
            .await;
            drop(conn);

            let base = Url::parse(&url_with_db(&admin_url(), t.name())).unwrap();
            let upstream = format!(
                "{}:{}",
                base.host_str().expect("pg host"),
                base.port_or_known_default().unwrap_or(5432)
            );
            let queries = Arc::new(AtomicUsize::new(0));
            let proxy_port = spawn_pg_counting_proxy(upstream, Arc::clone(&queries)).await;

            let mut proxied = base.clone();
            proxied.set_host(Some("127.0.0.1")).unwrap();
            proxied.set_port(Some(proxy_port)).unwrap();
            proxied.set_query(Some("sslmode=disable"));
            let proxy_url = proxied.to_string();
            let cfg = test_config(&proxy_url);
            let proxied_db = Db::connect(&cfg).await.expect("connect via proxy");
            let app = build_app(proxied_db, &proxy_url);

            // 1. 200 OK -> at most 2 SQL executions (1 story_id_by_slug + 1 public_chapter).
            queries.store(0, Ordering::SeqCst);
            let (s200, _, _) =
                get_json(app.clone(), "/api/v1/stories/counted-story/chapters/1").await;
            assert_eq!(s200, StatusCode::OK);
            let q200 = queries.load(Ordering::SeqCst);
            assert!(
                (1..=2).contains(&q200),
                "200 must execute 1..=2 queries, ran {q200}"
            );

            // 2. Unknown chapter -> at most 2 SQL executions.
            queries.store(0, Ordering::SeqCst);
            let (s404c, _, body404c) =
                get_json(app.clone(), "/api/v1/stories/counted-story/chapters/99").await;
            assert_eq!(s404c, StatusCode::NOT_FOUND);
            assert_eq!(body404c["error"]["code"], "catalog.chapter_not_found");
            let q404c = queries.load(Ordering::SeqCst);
            assert!(
                (1..=2).contains(&q404c),
                "unknown chapter must execute 1..=2 queries, ran {q404c}"
            );

            // 3. Unknown story -> exactly 1 SQL execution.
            queries.store(0, Ordering::SeqCst);
            let (s404s, _, body404s) =
                get_json(app, "/api/v1/stories/no-such-story/chapters/1").await;
            assert_eq!(s404s, StatusCode::NOT_FOUND);
            assert_eq!(body404s["error"]["code"], "catalog.story_not_found");
            let q404s = queries.load(Ordering::SeqCst);
            assert_eq!(q404s, 1, "unknown story must stop after 1 query");
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_openapi_schema() {
        run_with_timeout("http::chapter_openapi_schema", async {
            let doc_json =
                serde_json::to_value((catalog::module().openapi)()).expect("serialize openapi");
            let op = &doc_json["paths"]["/api/v1/stories/{slug}/chapters/{number}"]["get"];
            assert!(op["responses"]["200"].is_object(), "missing 200 response");
            assert!(op["responses"]["404"].is_object(), "missing 404 response");
            assert!(op["responses"]["422"].is_object(), "missing 422 response");
            assert!(
                doc_json["components"]["schemas"]["BlockDocument"].is_object(),
                "missing components.schemas.BlockDocument in module openapi"
            );

            let openapi_path = repo_root().join("backend/openapi.json");
            let committed: Value = serde_json::from_str(
                &std::fs::read_to_string(&openapi_path).expect("read backend/openapi.json"),
            )
            .expect("valid openapi.json");
            let cop = &committed["paths"]["/api/v1/stories/{slug}/chapters/{number}"]["get"];
            assert!(
                cop["responses"]["200"].is_object()
                    && cop["responses"]["404"].is_object()
                    && cop["responses"]["422"].is_object(),
                "backend/openapi.json missing chapter endpoint responses"
            );
            assert!(
                committed["components"]["schemas"]["BlockDocument"].is_object(),
                "backend/openapi.json missing components.schemas.BlockDocument"
            );
            assert!(
                catalog::module()
                    .error_codes
                    .contains(&"catalog.bad_chapter_number"),
                "module.error_codes missing catalog.bad_chapter_number"
            );
            assert!(
                catalog::module().error_codes.contains(&"catalog.bad_slug"),
                "module.error_codes missing catalog.bad_slug"
            );
        })
        .await;
    }
}
