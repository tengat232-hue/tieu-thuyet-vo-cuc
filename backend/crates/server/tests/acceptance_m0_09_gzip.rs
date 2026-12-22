//! Server-level gzip acceptance test for M0-09 (`GET /api/v1/stories/{slug}/chapters/{number}`).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-09/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use flate2::read::GzDecoder;
use http_body_util::BodyExt;
use kernel::{ChapterId, StoryId, SystemClock, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_GZIP_BYTES: usize = 15 * 1024;

fn admin_url() -> String {
    std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL must be set")
}

fn url_with_db(base: &str, db_name: &str) -> String {
    let mut u = Url::parse(base).expect("valid postgres URL");
    u.set_path(&format!("/{db_name}"));
    u.to_string()
}

fn vietnamese_chapter_doc() -> (Value, i32) {
    let vocab = [
        "thiên", "địa", "nhân", "kiếm", "đạo", "tu", "tiên", "huyền", "ảo", "vô", "cực", "linh",
        "khí", "nguyên", "thần", "phong", "vân", "lôi", "điện", "tuyết", "nguyệt", "nhật", "tinh",
        "hải", "sơn", "hà", "giang", "hồ", "bích", "huyết", "hồn", "phách", "tâm", "ý", "mệnh",
        "kiếp", "trần", "giới", "môn", "tông",
    ];
    let mut blocks = Vec::with_capacity(60);
    for p in 0..60_usize {
        let mut words = Vec::with_capacity(50);
        for w in 0..50_usize {
            let idx = (p * 17 + w * 13 + (w % 7) * 3) % vocab.len();
            words.push(vocab[idx]);
        }
        blocks.push(json!({
            "id": format!("p{}", p + 1),
            "type": "paragraph",
            "text": words.join(" "),
            "marks": []
        }));
    }
    (json!({ "version": 1, "blocks": blocks }), 3000)
}

mod http {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn chapter_gzip_under_15kb() {
        tokio::time::timeout(TEST_TIMEOUT, async {
            let t = TestDb::new().await;
            let mut conn = t.db.pool().acquire().await.unwrap();
            let author_id = UserId::new();
            let story_id = StoryId::new();
            let chapter_id = ChapterId::new();
            let rev_id = Uuid::now_v7();
            let (doc, words) = vietnamese_chapter_doc();

            sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
                .bind(author_id)
                .bind("Vô Cực")
                .execute(&mut *conn)
                .await
                .unwrap();
            sqlx::query(
                "insert into catalog.stories ( \
                    id, slug, author_id, title, synopsis, review_state, progress, \
                    published_chapter_count, word_count, last_chapter_at \
                ) values ($1, 'gzip-story', $2, 'Gzip Story', 'S', 'approved', 'ongoing', \
                          1, $3, now())",
            )
            .bind(story_id)
            .bind(author_id)
            .bind(i64::from(words))
            .execute(&mut *conn)
            .await
            .unwrap();
            sqlx::query(
                "insert into catalog.chapters ( \
                    id, story_id, number, draft_order, title, state, published_at, word_count \
                ) values ($1, $2, 1, 1, 'Chương 1', 'published', now(), $3)",
            )
            .bind(chapter_id.as_uuid())
            .bind(story_id)
            .bind(words)
            .execute(&mut *conn)
            .await
            .unwrap();
            sqlx::query(
                "insert into catalog.chapter_revisions ( \
                    id, chapter_id, revision_no, content, word_count, created_by \
                ) values ($1, $2, 1, $3, $4, $5)",
            )
            .bind(rev_id)
            .bind(chapter_id.as_uuid())
            .bind(&doc)
            .bind(words)
            .bind(author_id)
            .execute(&mut *conn)
            .await
            .unwrap();
            sqlx::query("update catalog.chapters set current_revision_id = $1 where id = $2")
                .bind(rev_id)
                .bind(chapter_id.as_uuid())
                .execute(&mut *conn)
                .await
                .unwrap();
            drop(conn);

            let db_url = url_with_db(&admin_url(), t.name());
            let map = HashMap::from([
                ("VOCUC_DATABASE_URL".to_owned(), db_url),
                (
                    "VOCUC_PUBLIC_ORIGIN".to_owned(),
                    "https://thuvienvocuc.example".to_owned(),
                ),
            ]);
            let cfg = Config::from_map(&map).expect("valid config");
            let module = catalog::module();
            let registry = Registry::build(&[module]).expect("registry builds");
            let state = AppState {
                db: t.db.clone(),
                ports: Arc::new(Ports::default()),
                config: Arc::new(cfg),
                clock: Arc::new(SystemClock),
                registry: Arc::new(registry),
            };
            let app = server::http::build_router(state, &[catalog::module()], Router::new());
            let req = Request::builder()
                .uri("/api/v1/stories/gzip-story/chapters/1")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap();
            let resp = app.oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            assert_eq!(
                resp.headers()
                    .get(header::CONTENT_ENCODING)
                    .and_then(|v| v.to_str().ok()),
                Some("gzip"),
                "expected gzip response for 3,000-word chapter"
            );
            let compressed = resp.into_body().collect().await.unwrap().to_bytes();
            assert!(
                compressed.len() <= MAX_GZIP_BYTES,
                "gzipped 3,000-word chapter was {} bytes (> {MAX_GZIP_BYTES})",
                compressed.len()
            );
            let mut decoded = String::new();
            GzDecoder::new(&compressed[..])
                .read_to_string(&mut decoded)
                .expect("valid gzip");
            let body: Value = serde_json::from_str(&decoded).expect("valid JSON");
            assert_eq!(body["wordCount"], 3000);
            assert_eq!(body["content"]["blocks"].as_array().unwrap().len(), 60);
        })
        .await
        .unwrap_or_else(|_| panic!("chapter_gzip_under_15kb timed out after {TEST_TIMEOUT:?}"));
    }
}
