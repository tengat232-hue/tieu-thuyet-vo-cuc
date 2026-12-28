//! `mfa` part: the second factor (ID-03).

use std::time::Duration;

use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use kernel::RequestId;
use platform::access::{Session, Verified};
use platform::http::ClientIp;
use platform::jobs::JobHandlerDef;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    Login2faRequest, MfaDisableRequest, MfaEnableRequest, MfaEnableResponse, MfaSetupRequest,
    MfaSetupResponse, ReauthRequest,
};

mod codes;
pub(crate) mod events;
pub(crate) mod steps;

fn done(result: Result<(), steps::Refused>, request_id: &RequestId) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused.answer(request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login/2fa",
    request_body = Login2faRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn login_2fa(
    State(state): State<AppState>,
    Extension(ip): Extension<ClientIp>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    Json(body): Json<Login2faRequest>,
) -> Response {
    steps::login(&state, ip.0, &headers, body, &request_id)
        .await
        .unwrap_or_else(|refused| refused.answer(&request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/reauth",
    request_body = ReauthRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn reauth(
    State(state): State<AppState>,
    Session(actor): Session,
    Extension(ip): Extension<ClientIp>,
    headers: HeaderMap,
    Json(body): Json<ReauthRequest>,
) -> Response {
    let result = steps::reauth(&state, &actor, ip.0, &headers, &body.code).await;
    done(result, &actor.ctx.request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/2fa/setup",
    request_body = MfaSetupRequest,
    responses((status = 200, description = "Declared, not built", body = MfaSetupResponse))
)]
pub async fn mfa_setup(
    State(state): State<AppState>,
    Verified(actor): Verified,
    Extension(ip): Extension<ClientIp>,
    Json(body): Json<MfaSetupRequest>,
) -> Response {
    match steps::setup(&state, &actor, ip.0, &body.password).await {
        Ok(answer) => Json(answer).into_response(),
        Err(refused) => refused.answer(&actor.ctx.request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/me/2fa/enable",
    request_body = MfaEnableRequest,
    responses((status = 200, description = "Declared, not built", body = MfaEnableResponse))
)]
pub async fn mfa_enable(
    State(state): State<AppState>,
    Verified(actor): Verified,
    Extension(ip): Extension<ClientIp>,
    headers: HeaderMap,
    Json(body): Json<MfaEnableRequest>,
) -> Response {
    match steps::enable(&state, &actor, ip.0, &headers, &body.code).await {
        Ok(answer) => Json(answer).into_response(),
        Err(refused) => refused.answer(&actor.ctx.request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/me/2fa/disable",
    request_body = MfaDisableRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn mfa_disable(
    State(state): State<AppState>,
    Verified(actor): Verified,
    Extension(ip): Extension<ClientIp>,
    Json(body): Json<MfaDisableRequest>,
) -> Response {
    let result = steps::disable(&state, &actor, ip.0, &body).await;
    done(result, &actor.ctx.request_id)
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

/// The jobs of this part.
const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: events::ALERT,
    handler: events::alert,
    timeout: Duration::from_secs(30),
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &["auth.mfa_already_on", "auth.mfa_not_set_up"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    /// The routes of this part in the document.
    #[test]
    fn declares_its_routes() {
        let document = serde_json::to_value(super::openapi()).unwrap();
        let mut declared = Vec::new();
        for (path, item) in document["paths"].as_object().unwrap() {
            for method in item.as_object().unwrap().keys() {
                declared.push((path.as_str(), method.as_str()));
            }
        }
        declared.sort_unstable();
        let mut expected = [
            ("/api/v1/auth/login/2fa", "post"),
            ("/api/v1/auth/reauth", "post"),
            ("/api/v1/me/2fa/setup", "post"),
            ("/api/v1/me/2fa/enable", "post"),
            ("/api/v1/me/2fa/disable", "post"),
        ];
        expected.sort_unstable();
        assert_eq!(declared, expected);
    }
}
