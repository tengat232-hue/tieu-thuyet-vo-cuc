//! `me` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{MeDto, PatchMeRequest};

#[utoipa::path(
    get,
    path = "/api/v1/me",
    responses((status = 200, description = "Declared, not built", body = MeDto))
)]
pub async fn get_me(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.me"), &request_id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/me",
    request_body = PatchMeRequest,
    responses((status = 200, description = "Declared, not built", body = MeDto))
)]
pub async fn patch_me(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.me"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_me, patch_me), components(schemas(MeDto, PatchMeRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me", get(get_me).patch(patch_me))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}
