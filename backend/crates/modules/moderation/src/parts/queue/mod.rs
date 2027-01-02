//! `queue` part: the queue, declared only (CN-03); MO-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::ReasonCode;
use crate::api::dto::{
    CaseDetailDto, CaseDto, CaseHistoryDto, CaseKindDto, CasePageDto, CaseReportDto, CaseStateDto,
    ClaimRequest, ClaimResponse, ClaimedByDto, DecideActionDto, ModerationPersonDto,
    ReleaseRequest, TargetTypeDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/mod/cases",
    params(("kind" = Option<CaseKindDto>, Query, description = "kind"), ("state" = Option<CaseStateDto>, Query, description = "state"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Cases by deadline", body = CasePageDto))
)]
pub async fn list_cases(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.queue"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/mod/cases/{id}",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 200, description = "One case", body = CaseDetailDto))
)]
pub async fn get_case(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.queue"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/mod/cases/{id}/claim",
    params(("id" = Uuid, Path, description = "id")),
    request_body = ClaimRequest,
    responses((status = 200, description = "The lease", body = ClaimResponse))
)]
pub async fn claim_case(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.queue"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/mod/cases/{id}/release",
    params(("id" = Uuid, Path, description = "id")),
    request_body = ReleaseRequest,
    responses((status = 204, description = "Released"))
)]
pub async fn release_case(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation.queue"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_cases, get_case, claim_case, release_case),
    components(schemas(
        CasePageDto,
        CaseDto,
        ClaimedByDto,
        CaseKindDto,
        CaseStateDto,
        TargetTypeDto,
        ReasonCode,
        CaseDetailDto,
        ModerationPersonDto,
        CaseReportDto,
        CaseHistoryDto,
        DecideActionDto,
        ClaimRequest,
        ClaimResponse,
        ReleaseRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/mod/cases", get(list_cases))
        .route("/mod/cases/{id}", get(get_case))
        .route("/mod/cases/{id}/claim", post(claim_case))
        .route("/mod/cases/{id}/release", post(release_case))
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
        t.declared("GET", "/api/v1/mod/cases").await;
        t.declared("GET", "/api/v1/mod/cases/{id}").await;
        t.declared("POST", "/api/v1/mod/cases/{id}/claim").await;
        t.declared("POST", "/api/v1/mod/cases/{id}/release").await;
    }
}
