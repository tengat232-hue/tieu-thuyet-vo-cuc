//! Acceptance tests for M0-35 (`GET /api/v1/stories`, the newest stories).
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use catalog::api::{AuthorRef, ListedStory, StoryProgress, newest_stories};
use http_body_util::BodyExt;
use kernel::{RequestId, StoryId, SystemClock, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

const PATH: &str = "/api/v1/stories";
/// 2023-11-14T22:13:20Z
const T0: i64 = 1_700_000_000;

/// CT-01 replaces the three routes of M0: its pack lies beside this file from its first
/// commit on. Before that the answers of M0 hold, after it those of CT-01.
fn ct_01() -> bool {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/acceptance_ct_01.rs")
        .exists()
}

fn app(t: &TestDb) -> Router {
    let config = Config::from_map(&HashMap::from([
        // The handler gets its pool from the state; this address is never used.
        (
            "VOCUC_DATABASE_URL".to_owned(),
            "postgres://nobody@127.0.0.1:1/none".to_owned(),
        ),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://thuvienvocuc.example".to_owned(),
        ),
    ]))
    .expect("test config");
    let state = AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&[catalog::module()]).expect("registry")),
    };
    Router::new()
        .nest("/api/v1", (catalog::module().routes)(Router::new()))
        .layer(axum::Extension(RequestId("acc-m0-35".to_owned())))
        .with_state(state)
}

async fn get(t: &TestDb, path: &str) -> (StatusCode, String, Value) {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = app(t).oneshot(request).await.unwrap();
    let status = response.status();
    let cache = response
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|e| panic!("{path}: {status}, not JSON ({e}): {bytes:?}"));
    (status, cache, body)
}

async fn author(t: &TestDb, pen_name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(id)
        .bind(pen_name)
        .execute(t.db.pool())
        .await
        .expect("insert author");
    id
}

/// A public story with one chapter, updated at `T0 + minute`.
async fn story(t: &TestDb, author: Uuid, slug: &str, minute: i64) -> Uuid {
    let id = Uuid::now_v7();
    insert(t, id, author, slug, minute).await;
    id
}

async fn insert(t: &TestDb, id: Uuid, author: Uuid, slug: &str, minute: i64) {
    sqlx::query(
        "insert into catalog.stories (id, slug, author_id, title, review_state, \
         published_chapter_count, last_chapter_at) \
         values ($1, $2, $3, 'Truyện ' || $2, 'approved', 1, to_timestamp($4))",
    )
    .bind(id)
    .bind(slug)
    .bind(author)
    .bind((T0 + minute * 60) as f64)
    .execute(t.db.pool())
    .await
    .expect("insert story");
}

fn slugs(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {body}"))
        .iter()
        .map(|s| s["slug"].as_str().unwrap().to_owned())
        .collect()
}

mod newest {
    use super::*;

    #[tokio::test]
    async fn exact_answer() {
        let t = TestDb::new().await;
        let who = author(&t, "Mộng Sinh").await;
        let id = story(&t, who, "kiem-dao", 0).await;
        sqlx::query(
            "update catalog.stories set progress = 'hiatus', published_chapter_count = 12, \
             synopsis = 'không có trong danh sách' where id = $1",
        )
        .bind(id)
        .execute(t.db.pool())
        .await
        .unwrap();

        let (status, cache, body) = get(&t, PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cache, "public, s-maxage=60, stale-while-revalidate=300");
        let mut expected = json!({"items": [{
            "id": id, "slug": "kiem-dao", "title": "Truyện kiem-dao",
            "author": {"userId": who, "penName": "Mộng Sinh"},
            "progress": "hiatus", "publishedChapterCount": 12,
            "lastChapterAt": "2023-11-14T22:13:20Z",
        }]});
        if ct_01() {
            expected["nextCursor"] = Value::Null;
            let card = &mut expected["items"][0];
            card["author"]["handle"] = Value::Null;
            card["cover"] = Value::Null;
            card["totalReads"] = json!(0);
            card["ratingAvg"] = Value::Null;
            card["ratingCount"] = json!(0);
        }
        assert_eq!(body, expected);

        let mut conn = t.db.pool().acquire().await.unwrap();
        let listed = newest_stories(&mut conn, 5).await.unwrap();
        let expected = ListedStory {
            id: StoryId::from_uuid(id),
            slug: "kiem-dao".to_owned(),
            title: "Truyện kiem-dao".to_owned(),
            author: AuthorRef {
                user_id: UserId::from_uuid(who),
                pen_name: "Mộng Sinh".to_owned(),
            },
            progress: StoryProgress::Hiatus,
            published_chapter_count: 12,
            last_chapter_at: Timestamp::from_offset(
                OffsetDateTime::from_unix_timestamp(T0).unwrap(),
            ),
        };
        assert_eq!(listed, vec![expected]);
    }

    #[tokio::test]
    async fn no_story_is_an_empty_list() {
        let t = TestDb::new().await;
        let (status, cache, body) = get(&t, PATH).await;
        assert_eq!(status, StatusCode::OK);
        let expected = if ct_01() {
            json!({"items": [], "nextCursor": null})
        } else {
            json!({"items": []})
        };
        assert_eq!(body, expected);
        assert_eq!(cache, "public, s-maxage=60, stale-while-revalidate=300");
    }

    #[tokio::test]
    async fn only_public_stories() {
        let t = TestDb::new().await;
        let who = author(&t, "Tác Giả").await;
        story(&t, who, "cong-khai", 0).await;
        // Each one is newer than the public story and differs from it in one point.
        for (i, change) in [
            "review_state = 'draft'",
            "review_state = 'pending_review'",
            "review_state = 'rejected'",
            "review_state = 'hidden'",
            "review_state = 'deleted'",
            "published_chapter_count = 0",
            "deleted_at = now()",
        ]
        .iter()
        .enumerate()
        {
            let id = story(&t, who, &format!("khong-{i}"), 1 + i as i64).await;
            sqlx::query(&format!(
                "update catalog.stories set {change} where id = '{id}'"
            ))
            .execute(t.db.pool())
            .await
            .unwrap();
        }
        assert_eq!(slugs(&get(&t, PATH).await.2), ["cong-khai"]);
    }

    #[tokio::test]
    async fn newest_first_and_ties_by_id() {
        let t = TestDb::new().await;
        let who = author(&t, "Tác Giả").await;
        // Neither the order of insertion nor the order of the ids is the order of the times.
        for (id, slug, minute) in [
            (3, "giua", 5),
            (9, "cu-nhat", 1),
            (1, "moi-nhat", 9),
            (4, "hoa-4", 7),
            (6, "hoa-6", 7),
            (5, "hoa-5", 7),
        ] {
            insert(&t, Uuid::from_u128(id), who, slug, minute).await;
        }
        let expected = ["moi-nhat", "hoa-6", "hoa-5", "hoa-4", "giua", "cu-nhat"];
        assert_eq!(slugs(&get(&t, PATH).await.2), expected);

        let mut conn = t.db.pool().acquire().await.unwrap();
        for limit in [0, 1, 3, 6, 7] {
            let got: Vec<String> = newest_stories(&mut conn, limit)
                .await
                .unwrap()
                .into_iter()
                .map(|s| s.slug)
                .collect();
            let end = (limit as usize).min(expected.len());
            assert_eq!(got, expected[..end], "limit {limit}");
        }
    }

    #[tokio::test]
    async fn twenty_at_most_whatever_is_asked() {
        let t = TestDb::new().await;
        let who = author(&t, "Tác Giả").await;
        for n in 1..=21 {
            story(&t, who, &format!("t-{n}"), n).await;
        }
        let expected: Vec<String> = (2..=21).rev().map(|n| format!("t-{n}")).collect();
        for query in [
            "",
            "?limit=500",
            "?limit=1",
            "?cursor=x&sort=reads",
            "?limit=abc",
        ] {
            let (status, _, body) = get(&t, &format!("{PATH}{query}")).await;
            if ct_01() && !query.is_empty() {
                // CT-01 reads the query string: one story, or a refusal.
                if query == "?limit=1" {
                    assert_eq!(slugs(&body), expected[..1], "{query}");
                } else {
                    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
                }
                continue;
            }
            assert_eq!(status, StatusCode::OK, "{query}");
            assert_eq!(slugs(&body), expected, "{query}");
        }
    }

    /// The counters of the running transaction say how many rows the query touched.
    #[tokio::test]
    async fn reads_only_what_it_shows() {
        let t = TestDb::new().await;
        let who = author(&t, "Tác Giả").await;
        sqlx::raw_sql(&format!(
            "insert into catalog.stories (id, slug, author_id, title, review_state, \
               published_chapter_count, last_chapter_at) \
             select gen_random_uuid(), 'truyen-' || n, '{who}', 'Truyện ' || n, 'approved', 1, \
               to_timestamp({T0} + (n * 7919) % 5000) from generate_series(1, 5000) n; \
             analyze catalog.stories; analyze catalog.author_profiles;"
        ))
        .execute(t.db.pool())
        .await
        .expect("5,000 stories");

        let mut tx = t.db.pool().begin().await.unwrap();
        assert_eq!(newest_stories(&mut tx, 20).await.unwrap().len(), 20);
        let (scans, by_scan, by_index): (i64, i64, i64) = sqlx::query_as(
            "select seq_scan, seq_tup_read, coalesce(idx_tup_fetch, 0) \
             from pg_stat_xact_user_tables where schemaname = 'catalog' and relname = 'stories'",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        println!("rows read: {by_scan} by scan, {by_index} by index");
        assert_eq!(scans, 0, "the whole table was read ({by_scan} rows)");
        assert!((20..=60).contains(&by_index), "{by_index} rows for 20");
    }

    #[test]
    fn openapi_has_the_path() {
        let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
            PathBuf::from,
        );
        let file = std::fs::read_to_string(root.join("backend/openapi.json")).unwrap();
        let committed: Value = serde_json::from_str(&file).unwrap();
        let module = serde_json::to_value((catalog::module().openapi)()).unwrap();
        for (name, doc) in [("module", module), ("backend/openapi.json", committed)] {
            let ok = &doc["paths"][PATH]["get"]["responses"]["200"];
            assert!(
                ok["content"]["application/json"]["schema"].is_object(),
                "{name}: no typed 200 for GET {PATH}"
            );
            assert!(
                doc["paths"]["/api/v1/stories/{slug}"]["get"].is_object(),
                "{name}: the story path is gone"
            );
        }
    }
}
