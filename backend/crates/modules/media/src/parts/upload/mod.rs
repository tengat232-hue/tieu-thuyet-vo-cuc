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
