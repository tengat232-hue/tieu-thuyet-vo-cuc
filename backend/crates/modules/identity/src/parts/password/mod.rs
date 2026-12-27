//! `password` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::ChangePasswordRequest;

#[utoipa::path(
    post,
    path = "/api/v1/me/password",
    request_body = ChangePasswordRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn change_password(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.password"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(change_password), components(schemas(ChangePasswordRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me/password", post(change_password))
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
