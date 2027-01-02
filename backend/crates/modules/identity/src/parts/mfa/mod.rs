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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new())
            .layer(axum::Extension(RequestId("cn01-test".to_owned())))
            .with_state(state);
        assert_eq!(
            status(&app, "POST", "/auth/login/2fa").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/auth/login/2fa"
        );
        assert_eq!(
            status(&app, "POST", "/auth/reauth").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/auth/reauth"
        );
        assert_eq!(
            status(&app, "POST", "/me/2fa/setup").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/me/2fa/setup"
        );
        assert_eq!(
            status(&app, "POST", "/me/2fa/enable").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/me/2fa/enable"
        );
        assert_eq!(
            status(&app, "POST", "/me/2fa/disable").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/me/2fa/disable"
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
            .entry("/api/v1/auth/login/2fa".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/auth/reauth".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/me/2fa/setup".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/me/2fa/enable".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/me/2fa/disable".to_owned())
            .or_default()
            .insert("post".to_owned());
        assert_eq!(declared, expected);
    }
}
