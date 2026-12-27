//! `mfa` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    Login2faRequest, MfaDisableRequest, MfaEnableRequest, MfaEnableResponse, MfaSetupRequest,
    MfaSetupResponse, ReauthRequest,
};

#[utoipa::path(
    post,
    path = "/api/v1/auth/login/2fa",
    request_body = Login2faRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn login_2fa(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.mfa"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/reauth",
    request_body = ReauthRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn reauth(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.mfa"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/2fa/setup",
    request_body = MfaSetupRequest,
    responses((status = 200, description = "Declared, not built", body = MfaSetupResponse))
)]
pub async fn mfa_setup(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.mfa"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/2fa/enable",
    request_body = MfaEnableRequest,
    responses((status = 200, description = "Declared, not built", body = MfaEnableResponse))
)]
pub async fn mfa_enable(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.mfa"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/2fa/disable",
    request_body = MfaDisableRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn mfa_disable(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.mfa"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(login_2fa, reauth, mfa_setup, mfa_enable, mfa_disable),
    components(schemas(
        Login2faRequest,
        MfaDisableRequest,
        MfaEnableRequest,
        MfaEnableResponse,
        MfaSetupRequest,
        MfaSetupResponse,
        ReauthRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/auth/login/2fa", post(login_2fa))
        .route("/auth/reauth", post(reauth))
        .route("/me/2fa/setup", post(mfa_setup))
        .route("/me/2fa/enable", post(mfa_enable))
        .route("/me/2fa/disable", post(mfa_disable))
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
