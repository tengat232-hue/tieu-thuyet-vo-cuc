//! `me` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{MeDto, PatchMeRequest};

#[utoipa::path(
    get,
    path = "/api/v1/me",
    responses((status = 200, description = "Declared, not built", body = MeDto))
)]
pub async fn get_me(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.me"), &request_id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/me",
    request_body = PatchMeRequest,
    responses((status = 200, description = "Declared, not built", body = MeDto))
)]
pub async fn patch_me(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.me"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_me, patch_me), components(schemas(MeDto, PatchMeRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me", get(get_me).patch(patch_me))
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
            get_me(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/me"
        );
        assert_eq!(
            patch_me(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "PATCH /api/v1/me"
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
            .entry("/api/v1/me".to_owned())
            .or_default()
            .insert("get".to_owned());
        expected
            .entry("/api/v1/me".to_owned())
            .or_default()
            .insert("patch".to_owned());
        assert_eq!(declared, expected);
    }
}
