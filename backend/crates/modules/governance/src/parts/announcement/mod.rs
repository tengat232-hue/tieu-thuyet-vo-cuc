//! `announcement` part: the banner routes, declared only (ID-03 builds them).

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{AnnouncementDto, PutAnnouncementRequest};

#[utoipa::path(
    get,
    path = "/api/v1/announcement",
    responses(
        (status = 200, description = "The active announcement", body = AnnouncementDto),
        (status = 204, description = "No announcement is active")
    )
)]
pub async fn get_announcement(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.announcement"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/announcement",
    request_body = PutAnnouncementRequest,
    responses((status = 204, description = "Announcement set"))
)]
pub async fn put_announcement(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.announcement"), &request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/announcement",
    responses((status = 204, description = "Announcement taken down"))
)]
pub async fn delete_announcement(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.announcement"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_announcement, put_announcement, delete_announcement),
    components(schemas(AnnouncementDto, PutAnnouncementRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/announcement", get(get_announcement)).route(
        "/admin/announcement",
        put(put_announcement).delete(delete_announcement),
    )
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "governance",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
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
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new())
            .layer(axum::Extension(RequestId("cn01-test".to_owned())))
            .with_state(state);
        assert_eq!(
            status(&app, "GET", "/announcement").await,
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/announcement"
        );
        assert_eq!(
            status(&app, "PUT", "/admin/announcement").await,
            StatusCode::NOT_IMPLEMENTED,
            "PUT /api/v1/admin/announcement"
        );
        assert_eq!(
            status(&app, "DELETE", "/admin/announcement").await,
            StatusCode::NOT_IMPLEMENTED,
            "DELETE /api/v1/admin/announcement"
        );
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/announcement".to_owned())
            .or_default()
            .insert("get".to_owned());
        expected
            .entry("/api/v1/admin/announcement".to_owned())
            .or_default()
            .insert("put".to_owned());
        expected
            .entry("/api/v1/admin/announcement".to_owned())
            .or_default()
            .insert("delete".to_owned());
        assert_eq!(declared, expected);
    }
}
