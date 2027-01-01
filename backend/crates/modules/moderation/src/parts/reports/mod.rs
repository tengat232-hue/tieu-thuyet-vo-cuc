//! `reports` part: reports and takedown requests, declared only (CN-03); MO-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::ReasonCode;
use crate::api::dto::{ReportRequest, TakedownRequest, TargetTypeDto};

#[utoipa::path(
    post,
    path = "/api/v1/reports",
    request_body = ReportRequest,
    responses((status = 202, description = "Taken"))
)]
pub async fn create_report(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.reports"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/takedown-requests",
    request_body = TakedownRequest,
    responses((status = 202, description = "Taken"))
)]
pub async fn create_takedown_request(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.reports"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create_report, create_takedown_request),
    components(schemas(ReportRequest, TakedownRequest, TargetTypeDto, ReasonCode))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/reports", post(create_report))
        .route("/takedown-requests", post(create_takedown_request))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "moderation",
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

    /// CN-03 declared routes of this part answer 501 until MO-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("POST", "/api/v1/reports").await;
        t.declared("POST", "/api/v1/takedown-requests").await;
    }
}
