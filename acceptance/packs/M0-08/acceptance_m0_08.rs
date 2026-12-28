//! Acceptance tests for M0-08 (`GET /api/v1/stories/{slug}`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-08/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
//! Integration tests never skip: a missing variable fails the test.
//!
//! Required in `backend/crates/modules/catalog/Cargo.toml` [dev-dependencies]:
//! axum, http-body-util, kernel,
//! `platform = { path = "../../platform", features = ["testing"] }`,
//! serde_json, sqlx, time, tokio (macros, rt, rt-multi-thread, time),
//! tower (util), url, uuid.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use http_body_util::BodyExt;
use kernel::{RequestId, StoryId, SystemClock, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Db, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const REQ_ID: &str = "acc-m0-08-req-1";

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        PathBuf::from,
    )
}

/// CT-01 replaces the three routes of M0: its pack lies beside this file from its first
/// commit on. Before that the answers of M0 hold, after it those of CT-01.
fn ct_01() -> bool {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/acceptance_ct_01.rs")
        .exists()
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

fn build_app(db: Db, db_name: &str) -> Router {
    let module = catalog::module();
    let registry = Registry::build(&[module]).expect("catalog module builds in registry");
    let state = AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(test_config(&url_with_db(&admin_url(), db_name))),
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
    synopsis: &str,
    review_state: &str,
    progress: &str,
    published_chapter_count: i32,
    word_count: i64,
    last_chapter_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
) {
    sqlx::query(
        "insert into catalog.stories ( \
            id, slug, author_id, title, synopsis, review_state, progress, \
            published_chapter_count, word_count, last_chapter_at, deleted_at \
        ) values ( \
            $1, $2, $3, $4, $5, $6::catalog.review_state, $7::catalog.story_progress, \
            $8, $9, $10, $11 \
        )",
    )
    .bind(id)
    .bind(slug)
    .bind(author_id)
    .bind(title)
    .bind(synopsis)
    .bind(review_state)
    .bind(progress)
    .bind(published_chapter_count)
    .bind(word_count)
    .bind(last_chapter_at.map(|t| t.as_offset()))
    .bind(deleted_at.map(|t| t.as_offset()))
    .execute(conn)
    .await
    .expect("insert story");
}

async fn seed_chapter(
    conn: &mut PgConnection,
    story_id: StoryId,
    number: Option<i32>,
    title: &str,
    state: &str,
    published_at: Option<Timestamp>,
    word_count: i32,
) {
    sqlx::query(
        "insert into catalog.chapters ( \
            id, story_id, number, draft_order, title, state, published_at, word_count \
        ) values ( \
            $1, $2, $3, coalesce($3, 1), $4, $5::catalog.chapter_state, $6, $7 \
        )",
    )
    .bind(Uuid::now_v7())
    .bind(story_id)
    .bind(number)
    .bind(title)
    .bind(state)
    .bind(published_at.map(|t| t.as_offset()))
    .bind(word_count)
    .execute(conn)
    .await
    .expect("insert chapter");
}

fn cache_control(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
}

mod http {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_200_shape() {
        run_with_timeout("http::story_200_shape", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id =
                UserId::from_uuid(Uuid::parse_str("01930000-0000-7000-8000-000000000001").unwrap());
            let story_id = StoryId::from_uuid(
                Uuid::parse_str("01930000-0000-7000-8000-000000000002").unwrap(),
            );
            let t1 = ts(1_700_000_000); // 2023-11-14T22:13:20Z
            let t2 = ts(1_700_003_600); // 2023-11-14T23:13:20Z

            seed_author(&mut conn, author_id, "Vô Cực Tác Giả").await;
            seed_story(
                &mut conn,
                story_id,
                "kiem-ton-vo-cuc",
                author_id,
                "Kiếm Tôn Vô Cực",
                "Hành trình tu tiên bất tận.",
                "approved",
                "completed",
                2,
                123_456,
                Some(t2),
                None,
            )
            .await;
            seed_chapter(
                &mut conn,
                story_id,
                Some(2),
                "Chương 2: Bí cảnh",
                "published",
                Some(t2),
                321,
            )
            .await;
            seed_chapter(
                &mut conn,
                story_id,
                Some(1),
                "Chương 1: Khởi đầu",
                "published",
                Some(t1),
                123,
            )
            .await;
            seed_chapter(&mut conn, story_id, None, "Bản nháp", "draft", None, 50).await;

            let app = build_app(t.db.clone(), t.name());
            let (status, headers, body) = get_json(app, "/api/v1/stories/kiem-ton-vo-cuc").await;
            assert_eq!(status, StatusCode::OK);
            let ct = headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                ct.starts_with("application/json"),
                "expected application/json, got {ct}"
            );

            let mut expected = json!({
                "id": "01930000-0000-7000-8000-000000000002",
                "slug": "kiem-ton-vo-cuc",
                "title": "Kiếm Tôn Vô Cực",
                "synopsis": "Hành trình tu tiên bất tận.",
                "author": {
                    "userId": "01930000-0000-7000-8000-000000000001",
                    "penName": "Vô Cực Tác Giả"
                },
                "progress": "completed",
                "publishedChapterCount": 2,
                "wordCount": 123456,
                "lastChapterAt": "2023-11-14T23:13:20Z",
                "chapters": [
                    {
                        "number": 1,
                        "title": "Chương 1: Khởi đầu",
                        "publishedAt": "2023-11-14T22:13:20Z"
                    },
                    {
                        "number": 2,
                        "title": "Chương 2: Bí cảnh",
                        "publishedAt": "2023-11-14T23:13:20Z"
                    }
                ]
            });
            if ct_01() {
                expected["author"]["handle"] = Value::Null;
                // The story has no time of its own here, so the first chapter says it.
                expected["firstPublishedAt"] = json!("2023-11-14T22:13:20Z");
                for field in ["cover", "ratingAvg"] {
                    expected[field] = Value::Null;
                }
                for field in ["genres", "tags"] {
                    expected[field] = json!([]);
                }
                for field in ["totalReads", "followerCount", "commentCount", "ratingCount"] {
                    expected[field] = json!(0);
                }
            }
            assert_eq!(body, expected);

            // Check ongoing and hiatus progress variants serialize in snake_case.
            for prog in ["ongoing", "hiatus"] {
                let sid = StoryId::new();
                let slug = format!("story-{prog}");
                seed_story(
                    &mut conn,
                    sid,
                    &slug,
                    author_id,
                    &slug,
                    "",
                    "approved",
                    prog,
                    1,
                    100,
                    Some(t1),
                    None,
                )
                .await;
                seed_chapter(&mut conn, sid, Some(1), "Ch 1", "published", Some(t1), 100).await;
                let (st, _, b) = get_json(
                    build_app(t.db.clone(), t.name()),
                    &format!("/api/v1/stories/{slug}"),
                )
                .await;
                assert_eq!(st, StatusCode::OK);
                assert_eq!(b["progress"], prog);
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_404_hidden() {
        run_with_timeout("http::story_404_hidden", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let now = ts(1_700_010_000);
            seed_author(&mut conn, author, "Tác Giả Ẩn").await;

            for (slug, state, count, deleted_at) in [
                ("hidden-story", "hidden", 1, None),
                ("rejected-story", "rejected", 1, None),
                ("deleted-story", "deleted", 1, None),
                ("soft-deleted-story", "approved", 1, Some(now)),
                ("draft-story", "draft", 1, None),
                ("pending-story", "pending_review", 1, None),
                ("empty-story", "approved", 0, None),
            ] {
                let sid = StoryId::new();
                seed_story(
                    &mut conn,
                    sid,
                    slug,
                    author,
                    slug,
                    "",
                    state,
                    "ongoing",
                    count,
                    100,
                    Some(now),
                    deleted_at,
                )
                .await;
                seed_chapter(&mut conn, sid, Some(1), "Ch 1", "published", Some(now), 100).await;

                let (status, headers, body) = get_json(
                    build_app(t.db.clone(), t.name()),
                    &format!("/api/v1/stories/{slug}"),
                )
                .await;
                assert_eq!(status, StatusCode::NOT_FOUND, "{slug} must return 404");
                assert_eq!(body["error"]["code"], "catalog.story_not_found");
                assert_eq!(body["error"]["requestId"], REQ_ID);
                assert!(body["error"].get("fields").is_none());
                assert_eq!(cache_control(&headers), Some("public, s-maxage=30"));
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_404_unknown() {
        run_with_timeout("http::story_404_unknown", async {
            let t = TestDb::new().await;
            let (status, headers, body) = get_json(
                build_app(t.db.clone(), t.name()),
                "/api/v1/stories/does-not-exist",
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(body["error"]["code"], "catalog.story_not_found");
            assert_eq!(body["error"]["requestId"], REQ_ID);
            assert!(
                body["error"]["message"]
                    .as_str()
                    .is_some_and(|m| !m.is_empty())
            );
            assert!(body["error"].get("fields").is_none());
            assert_eq!(cache_control(&headers), Some("public, s-maxage=30"));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_422_bad_slug_no_query() {
        run_with_timeout("http::story_422_bad_slug_no_query", async {
            let t = TestDb::new().await;
            let app = build_app(t.db.clone(), t.name());

            // Valid boundary slugs reach the DB and return 404 (not 422).
            let max_valid = "a".repeat(80);
            for valid in ["a", "0", "-", max_valid.as_str()] {
                let (status, _, body) =
                    get_json(app.clone(), &format!("/api/v1/stories/{valid}")).await;
                assert_eq!(status, StatusCode::NOT_FOUND, "valid slug {valid}");
                assert_eq!(body["error"]["code"], "catalog.story_not_found");
            }

            // Drop the database so any query fails (proves 422 never touches the DB).
            drop(t);

            let too_long = "a".repeat(81);
            for bad in [
                too_long.as_str(),
                "Kiem-Ton",
                "kiem_ton",
                "kiem.ton",
                "kiem%20ton",
                "ki%E1%BA%BFm",
                "a'or'1'='1",
                "%2e%2e",
            ] {
                let (status, _, body) =
                    get_json(app.clone(), &format!("/api/v1/stories/{bad}")).await;
                assert_eq!(
                    status,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "bad slug {bad} must return 422 without hitting DB"
                );
                assert_eq!(body["error"]["code"], "catalog.bad_slug");
                assert_eq!(body["error"]["requestId"], REQ_ID);
                assert!(
                    body["error"]["fields"]
                        .as_object()
                        .is_some_and(|f| f.contains_key("slug")),
                    "expected 'slug' in error.fields for {bad}: {body}"
                );
            }
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn story_cache_headers() {
        run_with_timeout("http::story_cache_headers", async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author = UserId::new();
            let sid = StoryId::new();
            let now = ts(1_700_020_000);
            seed_author(&mut conn, author, "Cache Author").await;
            seed_story(
                &mut conn,
                sid,
                "cache-story",
                author,
                "Cache Story",
                "",
                "approved",
                "ongoing",
                1,
                100,
                Some(now),
                None,
            )
            .await;
            seed_chapter(&mut conn, sid, Some(1), "Ch 1", "published", Some(now), 100).await;

            let app = build_app(t.db.clone(), t.name());
            let (s200, h200, _) = get_json(app.clone(), "/api/v1/stories/cache-story").await;
            assert_eq!(s200, StatusCode::OK);
            assert_eq!(
                cache_control(&h200),
                Some("public, s-maxage=60, stale-while-revalidate=300")
            );

            let (s404, h404, _) = get_json(app.clone(), "/api/v1/stories/nope").await;
            assert_eq!(s404, StatusCode::NOT_FOUND);
            assert_eq!(cache_control(&h404), Some("public, s-maxage=30"));

            let (s422, h422, _) = get_json(app, "/api/v1/stories/BAD_SLUG").await;
            assert_eq!(s422, StatusCode::UNPROCESSABLE_ENTITY);
            let cc422 = cache_control(&h422).unwrap_or("");
            assert!(
                !cc422.contains("s-maxage=60") && !cc422.contains("s-maxage=30"),
                "422 must not carry public s-maxage cache header: {cc422}"
            );
        })
        .await;
    }

    #[test]
    fn story_openapi_schema() {
        let module = catalog::module();
        for code in [
            "catalog.story_not_found",
            "catalog.chapter_not_found",
            "catalog.bad_slug",
        ] {
            assert!(
                module.error_codes.contains(&code),
                "catalog::module().error_codes missing {code}: {:?}",
                module.error_codes
            );
        }

        let mod_doc: Value = serde_json::to_value((module.openapi)()).expect("serialize openapi");
        let mod_get = &mod_doc["paths"]["/api/v1/stories/{slug}"]["get"];
        assert!(
            mod_get.is_object(),
            "catalog openapi must define GET /api/v1/stories/{{slug}}: {mod_doc}"
        );
        for code in ["200", "404", "422"] {
            assert!(
                mod_get["responses"].get(code).is_some(),
                "missing response {code} in catalog openapi: {mod_get}"
            );
        }

        let committed_path = repo_root().join("backend/openapi.json");
        let committed_raw = std::fs::read_to_string(&committed_path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", committed_path.display()));
        let committed: Value =
            serde_json::from_str(&committed_raw).expect("valid backend/openapi.json");
        let committed_get = &committed["paths"]["/api/v1/stories/{slug}"]["get"];
        assert!(
            committed_get.is_object(),
            "backend/openapi.json missing GET /api/v1/stories/{{slug}}"
        );
        for code in ["200", "404", "422"] {
            assert!(
                committed_get["responses"].get(code).is_some(),
                "backend/openapi.json missing response {code} on GET /api/v1/stories/{{slug}}"
            );
        }
    }
}
