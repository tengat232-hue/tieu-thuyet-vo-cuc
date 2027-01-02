//! `control_room` part: the control room, declared only (CN-03); ST-02 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    ActivityDto, ActivityItemDto, ActivitySourceDto, KpisDto, Reads24hDto, ReadsPointDto,
    UnusualItemDto, UnusualListDto, UnusualTestDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/admin/kpis",
    responses((status = 200, description = "The numbers now", body = KpisDto))
)]
pub async fn kpis(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console.control_room"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/reads-24h",
    responses((status = 200, description = "96 points", body = Reads24hDto))
)]
pub async fn reads_24h(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console.control_room"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/unusual",
    params(("day" = Option<String>, Query, description = "day"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Unusual traffic", body = UnusualListDto))
)]
pub async fn unusual(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console.control_room"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/activity",
    params(("after" = Option<String>, Query, description = "after"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "What happened", body = ActivityDto))
)]
pub async fn activity(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console.control_room"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(kpis, reads_24h, unusual, activity),
    components(schemas(
        KpisDto,
        Reads24hDto,
        ReadsPointDto,
        UnusualListDto,
        UnusualItemDto,
        UnusualTestDto,
        ActivityDto,
        ActivityItemDto,
        ActivitySourceDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/kpis", get(kpis))
        .route("/admin/reads-24h", get(reads_24h))
        .route("/admin/unusual", get(unusual))
        .route("/admin/activity", get(activity))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "console",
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
        t.declared("GET", "/api/v1/admin/kpis").await;
        t.declared("GET", "/api/v1/admin/reads-24h").await;
        t.declared("GET", "/api/v1/admin/unusual").await;
        t.declared("GET", "/api/v1/admin/activity").await;
    }
}
