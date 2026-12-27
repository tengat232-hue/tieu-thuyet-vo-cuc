//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use catalog::api::ListedStoryDto;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryKind {
    Hot,
    Weekly,
    Monthly,
    AllTime,
    New,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetRankingsKindAnswerItemsItem {
    pub rank: i32,
    #[schema(required = true)]
    pub movement: Option<i32>,
    pub value: f64,
    pub story: ListedStoryDto,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetRankingsKindAnswer {
    pub kind: DiscoveryKind,
    pub computed_at: String,
    #[schema(required = true)]
    pub compared_with: Option<String>,
    pub items: Vec<DiscoveryGetRankingsKindAnswerItemsItem>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetSearchAnswerItemsItemMarksItem {
    pub start: i32,
    pub length: i32,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetSearchAnswerItemsItem {
    pub story: ListedStoryDto,
    pub marks: Vec<DiscoveryGetSearchAnswerItemsItemMarksItem>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetSearchAnswer {
    pub items: Vec<DiscoveryGetSearchAnswerItemsItem>,
    #[schema(required = true)]
    pub did_you_mean: Option<String>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryCover {
    pub s: String,
    pub m: String,
    pub l: String,
    pub color: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetSearchSuggestAnswerItemsItem {
    pub slug: String,
    pub title: String,
    pub pen_name: String,
    #[schema(required = true)]
    pub cover: Option<DiscoveryCover>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct DiscoveryGetSearchSuggestAnswer {
    pub items: Vec<DiscoveryGetSearchSuggestAnswerItemsItem>,
}

#[utoipa::path(
    get,
    path = "/api/v1/rankings/{kind}",
    responses((status = 200, body = DiscoveryGetRankingsKindAnswer))
)]
pub async fn get_rankings_kind(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("discovery"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/search",
    params(
        ("q" = Option<String>, Query),
        ("genre" = Option<String>, Query),
        ("progress" = Option<String>, Query),
        ("sort" = Option<String>, Query),
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = DiscoveryGetSearchAnswer))
)]
pub async fn get_search(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("discovery"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/search/suggest",
    params(
        ("q" = Option<String>, Query),
    ),
    responses((status = 200, body = DiscoveryGetSearchSuggestAnswer))
)]
pub async fn get_search_suggest(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("discovery"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    get_rankings_kind,
    get_search,
    get_search_suggest,
))]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/rankings/{kind}", get(get_rankings_kind))
        .route("/search", get(get_search))
        .route("/search/suggest", get(get_search_suggest))
}

pub(crate) const fn declared() -> ModuleDef {
    ModuleDef {
        name: "discovery",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}
