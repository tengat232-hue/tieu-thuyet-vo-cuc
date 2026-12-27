//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatsPostPresenceRequest {}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatsRange {
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    Days90,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct StatsGetStudioStatsAnswerSeriesItem {
    pub day: String,
    pub reads: i32,
    pub follows: i32,
    pub comments: i32,
    pub ratings: i32,
    pub complete: bool,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct StatsNumbers {
    pub reads: i32,
    pub follows: i32,
    pub comments: i32,
    pub ratings: i32,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct StatsGetStudioStatsAnswerChange {
    #[schema(required = true)]
    pub reads: Option<f64>,
    #[schema(required = true)]
    pub follows: Option<f64>,
    #[schema(required = true)]
    pub comments: Option<f64>,
    #[schema(required = true)]
    pub ratings: Option<f64>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct StatsGetStudioStatsAnswerHeatItem {
    pub number: i32,
    pub title: String,
    pub reads: i32,
    pub rereads: i32,
    pub level: i32,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct StatsGetStudioStatsAnswer {
    pub series: Vec<StatsGetStudioStatsAnswerSeriesItem>,
    pub totals: StatsNumbers,
    pub change: StatsGetStudioStatsAnswerChange,
    pub heat: Vec<StatsGetStudioStatsAnswerHeatItem>,
}

#[utoipa::path(
    post,
    path = "/api/v1/presence",
    request_body = StatsPostPresenceRequest,
    responses((status = 204))
)]
pub async fn post_presence(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("stats"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/stats",
    params(
        ("storyId" = Option<String>, Query),
        ("range" = Option<StatsRange>, Query),
    ),
    responses((status = 200, body = StatsGetStudioStatsAnswer))
)]
pub async fn get_studio_stats(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("stats"), &id)
}

#[utoipa::path(get, path = "/api/v1/studio/stats/extra", responses((status = 204)))]
pub async fn get_extra(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("stats"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(post_presence, get_studio_stats, get_extra),
    components(schemas(StatsRange))
)]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/presence", post(post_presence))
        .route("/studio/stats", get(get_studio_stats))
        .route("/studio/stats/extra", get(get_extra))
}

pub(crate) const fn declared() -> ModuleDef {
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
