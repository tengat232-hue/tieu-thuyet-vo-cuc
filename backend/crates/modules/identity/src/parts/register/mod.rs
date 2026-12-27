//! `register` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{RegisterRequest, VerifyEmailRequest};

#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    request_body = RegisterRequest,
    responses((status = 201, description = "Declared, not built"))
)]
pub async fn register(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.register"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email",
    request_body = VerifyEmailRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn verify_email(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.register"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email/resend",
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn resend_verify_email(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.register"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(register, verify_email, resend_verify_email),
    components(schemas(RegisterRequest, VerifyEmailRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/auth/register", post(register))
        .route("/auth/verify-email", post(verify_email))
        .route("/auth/verify-email/resend", post(resend_verify_email))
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
