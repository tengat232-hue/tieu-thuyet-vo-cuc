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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::collections::{BTreeMap, BTreeSet};

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test]
    async fn declared_routes_answer_not_built() {
        assert_eq!(
            register(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/auth/register"
        );
        assert_eq!(
            verify_email(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/auth/verify-email"
        );
        assert_eq!(
            resend_verify_email(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/auth/verify-email/resend"
        );
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/auth/register".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/auth/verify-email".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/auth/verify-email/resend".to_owned())
            .or_default()
            .insert("post".to_owned());
        assert_eq!(declared, expected);
    }
}
