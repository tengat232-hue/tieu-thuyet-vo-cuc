//! `password` part: the changed password (ID-02).

use axum::extract::{Extension, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use platform::access::Session;
use platform::http::ClientIp;
use platform::{AppState, ModuleDef};

use crate::api::dto::ChangePasswordRequest;
use crate::parts::reset::steps;

#[utoipa::path(
    post,
    path = "/api/v1/me/password",
    request_body = ChangePasswordRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn change_password(
    State(state): State<AppState>,
    Session(actor): Session,
    Extension(ip): Extension<ClientIp>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordRequest>,
) -> Response {
    steps::change(&state, &actor, ip.0, &headers, body)
        .await
        .unwrap_or_else(|refused| refused.answer(&actor.ctx.request_id))
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(change_password), components(schemas(ChangePasswordRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me/password", post(change_password))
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
        let expected = [("/api/v1/me/password", "post")];
        assert_eq!(declared, expected);
    }
}
