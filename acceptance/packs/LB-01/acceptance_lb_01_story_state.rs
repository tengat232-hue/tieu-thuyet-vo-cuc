//! Acceptance test for LB-01: the one personal call of a story page, in the whole server.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/LB-01/` and checks
//! that the test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL`.
#![allow(clippy::pedantic)]

mod story_state {
    use std::collections::HashMap;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::extract::ConnectInfo;
    use axum::http::{Request, header};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use kernel::{Actor, Capability, RoleKey, StoryId, SystemClock, UserId};
    use library::api::{ReadMark, mark_read};
    use platform::testing::TestDb;
    use platform::{AppState, Config, Ports, Registry};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    /// Counts the statements that sqlx reports on this thread.
    struct Listener(Arc<AtomicUsize>);

    impl tracing::Subscriber for Listener {
        fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
            meta.target() == "sqlx::query"
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    fn reader(id: UserId) -> Actor {
        Actor::User {
            id,
            roles: vec![RoleKey("reader".to_owned())],
            capabilities: [Capability::LibraryManage].into_iter().collect(),
            verified: false,
            mfa_at: None,
            is_owner: false,
        }
    }

    /// Status, `Cache-Control` and body.
    async fn ask(app: &Router, who: Option<UserId>, story: StoryId) -> (u16, String, Value) {
        let mut request = Request::builder()
            .uri(format!("/api/v1/me/story-state/{story}"))
            .extension(ConnectInfo(SocketAddr::from(([203, 0, 113, 7], 9))));
        if let Some(id) = who {
            request = request.extension(reader(id));
        }
        let request = request.body(Body::empty()).expect("a request");
        let response = app.clone().oneshot(request).await.expect("an answer");
        let status = response.status().as_u16();
        let cache = response
            .headers()
            .get(header::CACHE_CONTROL)
            .map(|value| value.to_str().expect("text").to_owned())
            .unwrap_or_default();
        let bytes = to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("the body");
        let body = serde_json::from_slice(&bytes).unwrap_or_default();
        (status, cache, body)
    }

    #[tokio::test]
    async fn shape() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let modules = server::modules::modules();
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(SystemClock),
            registry: Arc::new(Registry::build(&modules).expect("the parts fit together")),
        };
        let app = server::http::build_router(state, &modules, Router::new());

        let (author, new, old) = (UserId::new(), UserId::new(), UserId::new());
        let story = StoryId::new();
        let mut conn = t.db.acquire().await.expect("a connection");
        sqlx::raw_sql(&format!(
            "insert into catalog.author_profiles (user_id, pen_name)
                 values ('{author}', 'Mộc Lan');
             insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, last_chapter_at)
                 values ('{story}', 'kiem-ton', '{author}', 'Kiếm Tôn', 'approved', 9, now());
             insert into library.library_entries (user_id, story_id, in_reading, last_read_at)
                 values ('{old}', '{story}', true, now());
             insert into library.reading_progress
                 (user_id, story_id, chapter_number, paragraph_id)
                 values ('{old}', '{story}', 7, 'p4');
             insert into community.story_follows (user_id, story_id) values ('{old}', '{story}');
             insert into community.author_follows (user_id, author_id)
                 values ('{old}', '{author}');
             insert into community.ratings (user_id, story_id, score)
                 values ('{old}', '{story}', 4)"
        ))
        .execute(&mut *conn)
        .await
        .expect("a reader with everything");
        let marks: Vec<ReadMark> = (1..=1_000)
            .filter(|n| n % 3 != 0)
            .map(|chapter_number| ReadMark {
                user: old,
                story,
                chapter_number,
            })
            .collect();
        mark_read(&mut conn, &marks).await.expect("mark_read");
        drop(conn);

        let (status, _, body) = ask(&app, None, story).await;
        let code = body["error"]["code"].as_str().unwrap_or_default();
        assert_eq!((status, code), (401, "auth.required"));

        let count = Arc::new(AtomicUsize::new(0));
        let guard = tracing::subscriber::set_default(Listener(count.clone()));
        let (status, cache, mut full) = ask(&app, Some(old), story).await;
        let taken = count.load(Ordering::SeqCst);
        drop(guard);
        assert!((2..=3).contains(&taken), "{taken} statements");
        assert_eq!((status, cache.as_str()), (200, "private, no-store"));

        // 1,000 chapters: bit n - 1 of the decoded bytes, the lowest bit of a byte first.
        let text = full["readBitmap"].as_str().expect("a text").to_owned();
        assert!(text.len() <= 172, "{} characters", text.len());
        let bytes = STANDARD.decode(&text).expect("Base64 with padding");
        for (bit, chapter) in (0..bytes.len() * 8).zip(1..) {
            let is_read = (bytes[bit / 8] >> (bit % 8)) & 1 == 1;
            let expected = chapter <= 1_000 && chapter % 3 != 0;
            assert_eq!(is_read, expected, "chapter {chapter}");
        }
        assert!(bytes.len() >= 125);
        full["readBitmap"] = json!("");
        let expected = json!({
            "inReading": true,
            "isFavorite": false,
            "following": true,
            "followingAuthor": true,
            "myRating": 4,
            "chapterNumber": 7,
            "paragraphId": "p4",
            "readBitmap": "",
        });
        assert_eq!(full, expected);

        // A new reader gets the same fields, and the same answer for a story that is
        // hidden or never was.
        let empty = json!({
            "inReading": false,
            "isFavorite": false,
            "following": false,
            "followingAuthor": false,
            "myRating": null,
            "chapterNumber": null,
            "paragraphId": null,
            "readBitmap": "",
        });
        let expected = (200, "private, no-store".to_owned(), empty);
        assert_eq!(ask(&app, Some(new), story).await, expected);
        assert_eq!(ask(&app, Some(new), StoryId::new()).await, expected);
        sqlx::query("update catalog.stories set review_state = 'hidden'")
            .execute(t.db.pool())
            .await
            .expect("hide the story");
        assert_eq!(ask(&app, Some(new), story).await, expected);
    }
}
