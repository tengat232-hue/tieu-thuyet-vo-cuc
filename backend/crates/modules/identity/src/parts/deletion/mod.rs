//! `deletion` part: leaving, and the end after 30 days (ID-02).

use std::time::Duration;

use axum::extract::{Extension, State};
use axum::response::Response;
use axum::routing::delete;
use axum::{Json, Router};
use platform::access::Session;
use platform::http::ClientIp;
use platform::jobs::{JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef};

use crate::api::dto::DeleteMeRequest;

mod steps;

#[utoipa::path(
    delete,
    path = "/api/v1/me",
    request_body = DeleteMeRequest,
    responses((status = 202, description = "Declared, not built"))
)]
pub async fn delete_me(
    State(state): State<AppState>,
    Session(actor): Session,
    Extension(ip): Extension<ClientIp>,
    Json(body): Json<DeleteMeRequest>,
) -> Response {
    steps::leave(&state, &actor, ip.0, body)
        .await
        .unwrap_or_else(|refused| refused.answer(&actor.ctx.request_id))
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(delete_me), components(schemas(DeleteMeRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me", delete(delete_me))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

const FINISH: &str = "identity.finish_deletions";

/// The jobs of this part.
const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: FINISH,
    handler: steps::finish_deletions,
    timeout: Duration::from_secs(300),
}];

const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: FINISH,
    every: Some(Duration::from_secs(3_600)),
    cron_utc: None,
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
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
        let expected = [("/api/v1/me", "delete")];
        assert_eq!(declared, expected);
    }
}
