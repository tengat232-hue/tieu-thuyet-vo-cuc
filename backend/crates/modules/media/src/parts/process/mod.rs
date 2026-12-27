//! `process` part: the state route, declared only (MD-01 builds it).

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{MediaDto, MediaVariantsDto};

#[utoipa::path(
    get,
    path = "/api/v1/media/{id}",
    params(("id" = String, Path, description = "Media id")),
    responses((status = 200, description = "State of the picture", body = MediaDto))
)]
pub async fn get_media(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("media.process"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_media), components(schemas(MediaDto, MediaVariantsDto)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/media/{id}", get(get_media))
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
