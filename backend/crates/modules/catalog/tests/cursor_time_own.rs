//! Coder's own test (CT-01): a time cursor far below the epoch is a
//! bad cursor (422 `pagination.bad_cursor`), never a database error.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::{Cursor, RequestId, SystemClock};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use tower::ServiceExt;

fn app(t: &TestDb) -> Router {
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
    (catalog::module().routes)(Router::new())
        .layer(axum::Extension(RequestId("own-ct-01-cursor".to_owned())))
        .with_state(state)
}

async fn get(app: &Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let body: Value = serde_json::from_slice(&bytes).expect("JSON");
    (status, body)
}

#[tokio::test]
async fn a_time_cursor_below_the_epoch_is_a_bad_cursor() {
    let t = TestDb::new().await;
    sqlx::raw_sql(
        "insert into catalog.author_profiles (user_id, pen_name) \
           values ('00000000-0000-0000-0000-000000000001', 'Mộng Sinh'); \
         insert into catalog.stories (id, slug, author_id, title, review_state, \
           published_chapter_count, first_published_at, last_chapter_at) \
         select gen_random_uuid(), v.slug, '00000000-0000-0000-0000-000000000001', v.slug, \
           'approved', 1, v.at, v.at \
         from (values ('truyen-mot', now()), \
                      ('truyen-hai', now() - interval '1 day')) v (slug, at)",
    )
    .execute(t.db.pool())
    .await
    .expect("stories");
    let app = app(&t);
    for sort in ["updated", "new"] {
        // A real cursor first, so its filter hash is the right one;
        // only the time inside it is then pushed below the epoch.
        let (status, body) = get(&app, &format!("/stories?sort={sort}&limit=1")).await;
        assert_eq!(status, StatusCode::OK, "{sort}: {body}");
        let raw = body["nextCursor"].as_str().expect("next cursor");
        let mut cursor: Value = Cursor::from_raw(raw).decode().expect("cursor JSON");
        cursor["v"] = json!("-9000000000000000000");
        let forged = Cursor::encode(&cursor).as_str().to_owned();
        let (status, body) = get(
            &app,
            &format!("/stories?sort={sort}&limit=1&cursor={forged}"),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{sort}: {body}");
        assert_eq!(body["error"]["code"], "pagination.bad_cursor", "{sort}");
    }
}
