//! `login` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{LoginRequest, LoginResponse};

#[utoipa::path(
    get,
    path = "/api/v1/auth/csrf",
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn csrf(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.login"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginRequest,
    responses((status = 200, description = "Declared, not built", body = LoginResponse))
)]
pub async fn login(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.login"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn logout(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.login"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(csrf, login, logout),
    components(schemas(LoginRequest, LoginResponse))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/auth/csrf", get(csrf))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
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
