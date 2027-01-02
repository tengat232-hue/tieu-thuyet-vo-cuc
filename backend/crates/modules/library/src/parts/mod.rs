//! One folder per part (CN-02), and what the parts share (LB-01).

use std::collections::BTreeMap;

use axum::response::Response;
use catalog::api::{StoryRef, story_refs};
use kernel::{AppError, RequestId, StoryId, UserId};
use platform::http::error_response;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::db_err;

pub mod bookmarks;
pub mod progress;
pub mod shelf;

/// Chapters 1 to 20,000 have a bit.
pub(crate) const LAST_CHAPTER: u32 = 20_000;

pub(crate) type Fields = BTreeMap<String, &'static str>;

pub(crate) fn invalid(fields: Fields) -> AppError {
    AppError::invalid("library.invalid", fields)
}

pub(crate) fn check(fields: Fields) -> Result<(), AppError> {
    if fields.is_empty() {
        return Ok(());
    }
    Err(invalid(fields))
}

pub(crate) fn check_chapter(number: u32, name: String, fields: &mut Fields) {
    if number == 0 {
        fields.insert(name, "too_small");
    } else if number > LAST_CHAPTER {
        fields.insert(name, "too_large");
    }
}

pub(crate) fn check_paragraph(id: Option<&str>, name: String, fields: &mut Fields) {
    let letter = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    if id.is_some_and(|id| !(1..=12).contains(&id.len()) || !id.bytes().all(letter)) {
        fields.insert(name, "invalid");
    }
}

pub(crate) fn bad_cursor() -> AppError {
    AppError::invalid("pagination.bad_cursor", Fields::new())
}

pub(crate) fn answer(result: Result<Response, AppError>, id: &RequestId) -> Response {
    result.unwrap_or_else(|error| error_response(&error, id))
}

/// Until the end of the transaction nobody else writes for this reader, so what is
/// counted stays true.
pub(crate) async fn lock_reader(conn: &mut PgConnection, user: UserId) -> Result<(), AppError> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('library:' || $1::text, 0))")
        .bind(user.as_uuid())
        .execute(conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// The stories by id, whether they are visible or not; an unknown one is missing.
pub(crate) async fn stories(
    conn: &mut PgConnection,
    ids: &[StoryId],
) -> Result<BTreeMap<Uuid, StoryRef>, AppError> {
    let mut found = BTreeMap::new();
    for group in ids.chunks(500) {
        for story in story_refs(conn, group).await? {
            found.insert(story.id.as_uuid(), story);
        }
    }
    Ok(found)
}

pub(crate) async fn must_be_visible(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<(), AppError> {
    let found = stories(conn, &[story]).await?;
    if found.values().any(|story| story.visible) {
        return Ok(());
    }
    if !found.is_empty() {
        return Err(AppError::forbidden("library.story_not_found"));
    }
    Err(AppError::not_found("library.story_not_found"))
}

#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::sync::Arc;

    use axum::Router;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use kernel::RequestId;
    use platform::testing::TestDb;
    use platform::{AppState, Config, Ports, Registry};
    use serde_json::Value;
    use tower::ServiceExt;

    /// One part, standing alone: its routes and its document.
    pub struct PartTest {
        app: Router,
        document: Value,
        _db: TestDb,
    }

    impl PartTest {
        pub async fn new(
            routes: fn(Router<AppState>) -> Router<AppState>,
            openapi: fn() -> utoipa::openapi::OpenApi,
        ) -> Self {
            let db = TestDb::new().await;
            let settings = HashMap::from([
                (
                    "VOCUC_DATABASE_URL".to_owned(),
                    "postgres://app@127.0.0.1:1/vocuc".to_owned(),
                ),
                (
                    "VOCUC_PUBLIC_ORIGIN".to_owned(),
                    "https://example.com".to_owned(),
                ),
                ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
                ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
            ]);
            let state = AppState {
                db: db.db.clone(),
                ports: Arc::new(Ports::default()),
                config: Arc::new(Config::from_map(&settings).expect("valid test config")),
                clock: Arc::new(kernel::SystemClock),
                registry: Arc::new(Registry::build(&[]).expect("an empty registry")),
            };
            let app = routes(Router::new())
                .layer(axum::Extension(RequestId("cn02-test".to_owned())))
                .with_state(state);
            let document = serde_json::to_value(openapi()).expect("the document is JSON");
            Self {
                app,
                document,
                _db: db,
            }
        }

        /// The path stands in the document of the part, with its method.
        pub fn documented(&self, method: &str, path: &str) {
            let operation = &self.document["paths"][path][method.to_lowercase()];
            assert!(operation.is_object(), "{method} {path} is not documented");
        }

        /// A declared route: documented, and answering 501 `server.not_built`
        /// to everybody, whatever the body holds.
        #[allow(dead_code)]
        pub async fn declared(&self, method: &str, path: &str) {
            self.documented(method, path);
            let uri = path
                .strip_prefix("/api/v1")
                .unwrap_or(path)
                .replace("{id}", "0197a000-0000-7000-8000-000000000001")
                .replace("{storyId}", "0197a000-0000-7000-8000-000000000001")
                .replace("{slug}", "truyen")
                .replace("{number}", "1")
                .replace("{handle}", "chi");
            let request = Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::from("not json"))
                .expect("a request");
            let response = self.app.clone().oneshot(request).await.expect("a response");
            assert_eq!(
                response.status(),
                StatusCode::NOT_IMPLEMENTED,
                "{method} {path}"
            );
        }
    }
}
