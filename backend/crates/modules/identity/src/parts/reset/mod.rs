//! `reset` part: a new password through the mail (ID-02).

use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use kernel::RequestId;
use platform::http::{ClientIp, error_response};
use platform::{AppState, ModuleDef};

use crate::api::dto::{PasswordResetConfirmRequest, PasswordResetRequest};
use crate::parts::register::accounts::plain;

pub(crate) mod steps;

#[utoipa::path(
    post,
    path = "/api/v1/auth/password-reset",
    request_body = PasswordResetRequest,
    responses((status = 202, description = "Declared, not built"))
)]
pub async fn password_reset(
    State(state): State<AppState>,
    Extension(ip): Extension<ClientIp>,
    Extension(request_id): Extension<RequestId>,
    Json(body): Json<PasswordResetRequest>,
) -> Response {
    let result = steps::ask(&state, ip.0, body).await;
    plain(result, StatusCode::ACCEPTED, &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/password-reset/confirm",
    request_body = PasswordResetConfirmRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn password_reset_confirm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(body): Json<PasswordResetConfirmRequest>,
) -> Response {
    steps::set_new(&state, body, &request_id)
        .await
        .unwrap_or_else(|error| error_response(&error, &request_id))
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
            ("/api/v1/auth/password-reset", "post"),
            ("/api/v1/auth/password-reset/confirm", "post"),
        ];
        assert_eq!(declared, expected);
    }
}
