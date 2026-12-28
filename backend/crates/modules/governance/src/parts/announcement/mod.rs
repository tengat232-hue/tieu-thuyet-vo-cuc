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
    use axum::http::StatusCode;
    use std::collections::{BTreeMap, BTreeSet};

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test]
    async fn declared_routes_answer_not_built() {
        assert_eq!(
            get_announcement(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/announcement"
        );
        assert_eq!(
            put_announcement(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "PUT /api/v1/admin/announcement"
        );
        assert_eq!(
            delete_announcement(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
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
