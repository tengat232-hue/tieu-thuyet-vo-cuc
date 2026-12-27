//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminKpisAnswer {
    pub at: String,
    #[schema(required = true)]
    pub readers_online: Option<i32>,
    #[schema(required = true)]
    pub reads_today: Option<i32>,
    #[schema(required = true)]
    pub new_chapters_today: Option<i32>,
    #[schema(required = true)]
    pub open_cases: Option<i32>,
    #[schema(required = true)]
    pub overdue_cases: Option<i32>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminReads24hAnswerPointsItem {
    pub at: String,
    #[schema(required = true)]
    pub value: Option<i32>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminReads24hAnswer {
    pub points: Vec<ConsoleGetAdminReads24hAnswerPointsItem>,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConsoleTest {
    Burst,
    Diversity,
    Jump,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminUnusualAnswerItemsItem {
    pub story_id: String,
    pub title: String,
    pub day: String,
    pub test: ConsoleTest,
    pub reads: i32,
    #[schema(required = true)]
    pub ratio: Option<f64>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminUnusualAnswer {
    pub items: Vec<ConsoleGetAdminUnusualAnswerItemsItem>,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConsoleSource {
    Decision,
    Audit,
    Chapter,
    Account,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminActivityAnswerItemsItem {
    pub source: ConsoleSource,
    pub id: String,
    pub at: String,
    #[schema(required = true)]
    pub actor: Option<String>,
    pub action: String,
    #[schema(required = true)]
    pub title: Option<String>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ConsoleGetAdminActivityAnswer {
    pub items: Vec<ConsoleGetAdminActivityAnswerItemsItem>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/kpis",
    responses((status = 200, body = ConsoleGetAdminKpisAnswer))
)]
pub async fn get_admin_kpis(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/reads-24h",
    responses((status = 200, body = ConsoleGetAdminReads24hAnswer))
)]
pub async fn get_admin_reads_24h(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/unusual",
    params(
        ("day" = Option<String>, Query),
    ),
    responses((status = 200, body = ConsoleGetAdminUnusualAnswer))
)]
pub async fn get_admin_unusual(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/activity",
    params(
        ("after" = Option<String>, Query),
    ),
    responses((status = 200, body = ConsoleGetAdminActivityAnswer))
)]
pub async fn get_admin_activity(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("console"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    get_admin_kpis,
    get_admin_reads_24h,
    get_admin_unusual,
    get_admin_activity,
))]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/kpis", get(get_admin_kpis))
        .route("/admin/reads-24h", get(get_admin_reads_24h))
        .route("/admin/unusual", get(get_admin_unusual))
        .route("/admin/activity", get(get_admin_activity))
}

pub(crate) const fn declared() -> ModuleDef {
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
