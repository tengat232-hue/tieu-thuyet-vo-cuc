//! `register` part: a new account, its address, and the mails (ID-02).

use std::time::Duration;

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use kernel::{Actor, RequestId};
use platform::access::Session;
use platform::http::ClientIp;
use platform::jobs::JobHandlerDef;
use platform::{AppState, ModuleDef};

use crate::api::dto::{RegisterRequest, VerifyEmailRequest};

pub(crate) mod accounts;
mod mail;

#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    request_body = RegisterRequest,
    responses((status = 201, description = "Declared, not built"))
)]
pub async fn register(
    State(state): State<AppState>,
    Extension(ip): Extension<ClientIp>,
    Extension(request_id): Extension<RequestId>,
    Json(body): Json<RegisterRequest>,
) -> Response {
    let result = accounts::register(&state, ip.0, body).await;
    accounts::plain(result, StatusCode::CREATED, &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email",
    request_body = VerifyEmailRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn verify_email(
    State(state): State<AppState>,
    Extension(ip): Extension<ClientIp>,
    Extension(request_id): Extension<RequestId>,
    actor: Option<Extension<Actor>>,
    Json(body): Json<VerifyEmailRequest>,
) -> Response {
    let actor = actor.as_ref().map(|actor| &actor.0);
    match accounts::verify(&state, ip.0, actor, body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => refused.answer(&request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email/resend",
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn resend_verify_email(
    State(state): State<AppState>,
    Session(actor): Session,
) -> Response {
    let result = accounts::resend(&state, actor.id).await;
    accounts::plain(result, StatusCode::NO_CONTENT, &actor.ctx.request_id)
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

/// The jobs of this part.
const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "identity.email_send",
    handler: mail::email_send,
    timeout: Duration::from_secs(60),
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
        error_codes: &["auth.consent_required"],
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
        let expected = [
            ("/api/v1/auth/register", "post"),
            ("/api/v1/auth/verify-email", "post"),
            ("/api/v1/auth/verify-email/resend", "post"),
        ];
        assert_eq!(declared, expected);
    }
}
