//! `reset` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{PasswordResetConfirmRequest, PasswordResetRequest};

#[utoipa::path(
    post,
    path = "/api/v1/auth/password-reset",
    request_body = PasswordResetRequest,
    responses((status = 202, description = "Declared, not built"))
)]
pub async fn password_reset(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.reset"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/password-reset/confirm",
    request_body = PasswordResetConfirmRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn password_reset_confirm(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.reset"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(password_reset, password_reset_confirm),
    components(schemas(PasswordResetConfirmRequest, PasswordResetRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/auth/password-reset", post(password_reset))
        .route("/auth/password-reset/confirm", post(password_reset_confirm))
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
