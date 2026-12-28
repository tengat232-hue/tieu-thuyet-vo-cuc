//! `login` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::extract::{Extension, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::RequestId;
use platform::access::Session;
use platform::http::{ClientIp, error_response};
use platform::{AppState, ModuleDef};

use crate::api::dto::{LoginRequest, LoginResponse};
use crate::id01;

#[utoipa::path(
    get,
    path = "/api/v1/auth/csrf",
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn csrf() -> Response {
    id01::csrf()
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginRequest,
    responses((status = 200, description = "Declared, not built", body = LoginResponse))
)]
pub async fn login(
    State(state): State<AppState>,
    client: Extension<ClientIp>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Response {
    id01::login(&state, client.0.0, &headers, body, &request_id).await
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn logout(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    _session: Session,
    headers: HeaderMap,
) -> Response {
    id01::logout(&state, &headers)
        .await
        .unwrap_or_else(|e| error_response(&e, &request_id))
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
        error_codes: &[
            "auth.bad_credentials",
            "auth.suspended",
            "auth.banned",
            "auth.captcha_required",
            "auth.busy",
        ],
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
            ("/api/v1/auth/csrf", "get"),
            ("/api/v1/auth/login", "post"),
            ("/api/v1/auth/logout", "post"),
        ];
        expected.sort_unstable();
        assert_eq!(declared, expected);
    }
}
