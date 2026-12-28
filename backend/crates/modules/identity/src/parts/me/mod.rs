//! `me` part: what an account sees and changes of itself (ID-02).

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, RequestId};
use platform::access::Session;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{MeDto, PatchMeRequest};

mod profile;

fn answer(result: Result<MeDto, AppError>, request_id: &RequestId) -> Response {
    match result {
        Ok(me) => {
            let mut all = serde_json::to_value(me).unwrap_or_default();
            all["status"] = "active".into();
            Json(all).into_response()
        }
        Err(error) => error_response(&error, request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/me",
    responses((status = 200, description = "Declared, not built", body = MeDto))
)]
pub async fn get_me(State(state): State<AppState>, Session(actor): Session) -> Response {
    let result = profile::read(&state, &actor).await;
    answer(result, &actor.ctx.request_id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/me",
    request_body = PatchMeRequest,
    responses((status = 200, description = "Declared, not built", body = MeDto))
)]
pub async fn patch_me(
    State(state): State<AppState>,
    Session(actor): Session,
    Json(body): Json<PatchMeRequest>,
) -> Response {
    let result = profile::change(&state, &actor, body).await;
    answer(result, &actor.ctx.request_id)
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
        error_codes: &["auth.display_name_invalid", "auth.bio_invalid"],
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
        let expected = [("/api/v1/me", "get"), ("/api/v1/me", "patch")];
        assert_eq!(declared, expected);
    }
}
