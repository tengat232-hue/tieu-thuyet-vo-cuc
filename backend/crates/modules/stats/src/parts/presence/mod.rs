//! `presence` part: readers online, declared only (CN-03); ST-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::PresenceRequest;

#[utoipa::path(
    post,
    path = "/api/v1/presence",
    request_body = PresenceRequest,
    responses((status = 204, description = "Taken"))
)]
pub async fn presence(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("stats.presence"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(presence), components(schemas(PresenceRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/presence", post(presence))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "stats",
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
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until ST-02 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("POST", "/api/v1/presence").await;
    }
}
