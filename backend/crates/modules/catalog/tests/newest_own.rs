//! Coder's own tests (M0-35): `GET /api/v1/stories` when the database fails.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use kernel::{RequestId, SystemClock};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use tower::ServiceExt;

/// The answer must be the error envelope: no cause, and nothing that lets a cache keep it.
async fn assert_internal_error(t: &TestDb) {
    let config = Config::from_map(&HashMap::from([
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
    let app = (catalog::module().routes)(Router::new())
        .layer(axum::Extension(RequestId("own-m0-35".to_owned())))
        .with_state(state);
    let request = Request::builder()
        .uri("/stories")
        .body(Body::empty())
        .expect("request");
    let response = app.oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers().get(header::CACHE_CONTROL), None);
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let body: Value = serde_json::from_slice(&bytes).expect("JSON");
    let code = "internal.error";
    let expected = json!({"error": {"code": code, "message": code, "requestId": "own-m0-35"}});
    assert_eq!(body, expected);
}

#[tokio::test]
async fn a_failed_query_is_an_error_without_details() {
    let t = TestDb::new().await;
    sqlx::query("alter table catalog.stories rename to gone")
        .execute(t.db.pool())
        .await
        .expect("rename");
    assert_internal_error(&t).await;
}

#[tokio::test]
async fn no_connection_is_an_error_without_details() {
    let t = TestDb::new().await;
    t.db.pool().close().await;
    assert_internal_error(&t).await;
}

/// Seeded or imported data may lack the time; the index would put such a story first.
#[tokio::test]
async fn a_story_without_a_time_is_not_listed() {
    let t = TestDb::new().await;
    sqlx::raw_sql(
        "insert into catalog.author_profiles (user_id, pen_name) \
           values ('00000000-0000-0000-0000-000000000001', 'Mộng Sinh'); \
         insert into catalog.stories (id, slug, author_id, title, review_state, \
           published_chapter_count, last_chapter_at) \
         select gen_random_uuid(), v.slug, '00000000-0000-0000-0000-000000000001', v.slug, \
           'approved', 1, v.at \
         from (values ('khong-gio', null), ('co-gio', now())) v (slug, at)",
    )
    .execute(t.db.pool())
    .await
    .expect("stories");
    let mut conn = t.db.pool().acquire().await.expect("connection");
    let slugs: Vec<String> = catalog::api::newest_stories(&mut conn, 20)
        .await
        .expect("list")
        .into_iter()
        .map(|s| s.slug)
        .collect();
    assert_eq!(slugs, ["co-gio"]);
}
