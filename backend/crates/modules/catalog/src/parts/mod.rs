//! One folder per part (CN-02). Declared routes answer `server.not_built`
//! until the module that owns the part builds them.

pub mod anchors;
pub mod author;
pub mod counters;
pub mod drafts;
pub mod export;
pub mod genres;
pub mod import;
pub mod list;
pub mod milestones;
pub mod publish;
pub mod refresh;
pub mod review;
pub mod search;
pub mod story_page;
pub mod studio_chapters;
pub mod studio_story;
pub mod visibility;

use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId};
use platform::http::error_response;
use serde_json::Value;

pub const VISIBLE: &str =
    "s.review_state = 'approved' and s.published_chapter_count > 0 and s.deleted_at is null";

/// 200 for a minute, 404 and 410 for half a minute, everything else not at all.
pub fn answer(result: Result<Value, AppError>, request_id: &RequestId) -> Response {
    let (mut response, cache) = match result {
        Ok(body) => (
            axum::Json(body).into_response(),
            Some("public, s-maxage=60, stale-while-revalidate=300"),
        ),
        Err(err) => (
            error_response(&err, request_id),
            [404, 410]
                .contains(&err.status)
                .then_some("public, s-maxage=30"),
        ),
    };
    if let Some(cache) = cache {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    }
    response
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
            let app = routes(
                Router::new().route("/probe", axum::routing::get(|| async { StatusCode::OK })),
            )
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
        pub async fn declared(&self, method: &str, path: &str) {
            self.documented(method, path);
            let uri = path
                .strip_prefix("/api/v1")
                .unwrap_or(path)
                .replace("{id}", "0197a000-0000-7000-8000-000000000001")
                .replace("{importId}", "0197a000-0000-7000-8000-000000000001")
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

        /// A part with facades only declares no route: it keeps the routes
        /// already registered and its document names no path.
        pub async fn no_routes(&self) {
            let paths = &self.document["paths"];
            assert!(
                paths.is_null() || paths.as_object().is_some_and(serde_json::Map::is_empty),
                "no routes, not {paths}"
            );
            assert_eq!(
                self.document["info"]["title"], "catalog",
                "the document of the part, not a default one"
            );
            let request = Request::builder()
                .uri("/probe")
                .body(Body::empty())
                .expect("a request");
            let response = self.app.clone().oneshot(request).await.expect("a response");
            assert_eq!(response.status(), StatusCode::OK, "registered routes stay");
        }
    }
}
