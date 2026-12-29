//! `decide` part: deciding, declared only (CN-03); MO-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::post;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::ReasonCode;
use crate::api::dto::{AdminTakedownRequest, DecideActionDto, DecideRequest, TargetTypeDto};

#[utoipa::path(
    post,
    path = "/api/v1/mod/cases/{id}/decide",
    params(("id" = Uuid, Path, description = "id")),
    request_body = DecideRequest,
    responses((status = 204, description = "Decided"))
)]
pub async fn decide_case(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.decide"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/takedowns",
    request_body = AdminTakedownRequest,
    responses((status = 204, description = "Taken down"))
)]
pub async fn admin_takedown(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.decide"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(decide_case, admin_takedown),
    components(schemas(
        DecideRequest,
        DecideActionDto,
        ReasonCode,
        AdminTakedownRequest,
        TargetTypeDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/mod/cases/{id}/decide", post(decide_case))
        .route("/admin/takedowns", post(admin_takedown))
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
        t.declared("POST", "/api/v1/mod/cases/{id}/decide").await;
        t.declared("POST", "/api/v1/admin/takedowns").await;
    }
}
