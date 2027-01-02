//! `control_room` part: the numbers, the 24-hour chart, unusual traffic and the live list
//! (ST-02). Polled by every open control room.

mod chart;
mod numbers;

use std::sync::Arc;

use axum::extract::{Extension, State};
use axum::http::Uri;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, Capability, RequestId};
use platform::access::Cap;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    ActivityDto, ActivityItemDto, ActivitySourceDto, KpisDto, Reads24hDto, ReadsPointDto,
    UnusualItemDto, UnusualListDto, UnusualTestDto,
};
use crate::parts::activity::page;
use numbers::KeptKpis;

/// Who may see the control room.
type Viewer = Cap<{ Capability::AdminDashboardView as u8 }>;

fn answer<T: serde::Serialize>(result: Result<T, AppError>, request_id: &RequestId) -> Response {
    match result {
        Ok(body) => Json(body).into_response(),
        Err(error) => error_response(&error, request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/kpis",
    responses((status = 200, description = "The numbers now", body = KpisDto))
)]
pub async fn kpis(
    State(state): State<AppState>,
    _viewer: Viewer,
    Extension(kept): Extension<Arc<KeptKpis>>,
) -> Response {
    Json(kept.current(&state).await).into_response()
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/reads-24h",
    responses((status = 200, description = "96 points", body = Reads24hDto))
)]
pub async fn reads_24h(
    State(state): State<AppState>,
    viewer: platform::access::Session,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    answer(chart::points(&state, viewer.0.ctx.now).await, &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/unusual",
    params(("day" = Option<String>, Query, description = "day"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Unusual traffic", body = UnusualListDto))
)]
pub async fn unusual(
    State(state): State<AppState>,
    viewer: Viewer,
    Extension(request_id): Extension<RequestId>,
    uri: Uri,
) -> Response {
    let list = numbers::unusual(&state, viewer.0.ctx.now, &uri).await;
    answer(list, &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/activity",
    params(("after" = Option<String>, Query, description = "after"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "What happened", body = ActivityDto))
)]
pub async fn activity(
    State(state): State<AppState>,
    viewer: Viewer,
    Extension(request_id): Extension<RequestId>,
    uri: Uri,
) -> Response {
    answer(page(&state, &viewer.0.ctx, &uri).await, &request_id)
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
    // The kept answer belongs to this router and to its one route.
    let kept = Arc::new(KeptKpis::default());
    router
        .route("/admin/kpis", get(kpis).layer(Extension(kept)))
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
        error_codes: &["console.bad_filter"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::documented;

    #[test]
    fn routes_are_documented() {
        let document = serde_json::to_value(openapi()).expect("the document is JSON");
        documented(&document, "GET", "/api/v1/admin/kpis");
        documented(&document, "GET", "/api/v1/admin/reads-24h");
        documented(&document, "GET", "/api/v1/admin/unusual");
        documented(&document, "GET", "/api/v1/admin/activity");
    }
}
