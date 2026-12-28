//! `upload` part: the upload route, declared only (MD-01 builds it).

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::UploadResponse;

#[utoipa::path(
    post,
    path = "/api/v1/media",
    params(
        ("purpose" = String, Query, description = "What the picture is for"),
        ("X-Content-SHA256" = String, Header, description = "SHA-256 of the bytes, hex")
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 202, description = "Upload accepted", body = UploadResponse))
)]
pub async fn upload(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("media.upload"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(upload), components(schemas(UploadResponse)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/media", post(upload))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "media",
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
            upload(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/media"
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
            .entry("/api/v1/media".to_owned())
            .or_default()
            .insert("post".to_owned());
        assert_eq!(declared, expected);
    }
}
