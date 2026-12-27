//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModerationTargetType {
    Story,
    Chapter,
    Comment,
    User,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModerationReasonCode {
    Spam,
    Harassment,
    Hate,
    Violence,
    Sexual,
    Minors,
    Copyright,
    NotReady,
    WrongInfo,
    Other,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostReportsRequest {
    pub target_type: ModerationTargetType,
    pub target_id: String,
    pub reason: ModerationReasonCode,
    pub details: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostTakedownRequestsRequest {
    pub claimant_name: String,
    pub claimant_email: String,
    pub work_title: String,
    pub urls: Vec<String>,
    pub statement: String,
    pub captcha: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModerationKind {
    StoryReview,
    ContentReport,
    UserReport,
    Copyright,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModerationState {
    Open,
    InReview,
    Resolved,
    Dismissed,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationCaseClaimedBy {
    pub display_name: String,
    pub until: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationCase {
    pub id: String,
    pub kind: ModerationKind,
    pub state: ModerationState,
    pub target_type: ModerationTargetType,
    pub title: String,
    pub reasons: Vec<ModerationReasonCode>,
    pub report_count: i32,
    pub created_at: String,
    pub due_at: String,
    #[schema(required = true)]
    pub claimed_by: Option<ModerationCaseClaimedBy>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationGetModCasesAnswer {
    pub items: Vec<ModerationCase>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    pub open_count: i32,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationCaseClaimedBy {
    pub display_name: String,
    pub until: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationPerson {
    pub id: String,
    pub handle: String,
    pub display_name: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationGetModCasesIdAnswerReportsItem {
    pub reason: ModerationReasonCode,
    #[schema(required = true)]
    pub details: Option<String>,
    pub at: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationGetModCasesIdAnswerHistoryItem {
    pub action: String,
    #[schema(required = true)]
    pub reason: Option<ModerationReasonCode>,
    pub at: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModerationGetModCasesIdAnswerActionsItem {
    Approve,
    Reject,
    Hide,
    Restore,
    Dismiss,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationGetModCasesIdAnswer {
    pub id: String,
    pub kind: ModerationKind,
    pub state: ModerationState,
    pub target_type: ModerationTargetType,
    pub title: String,
    pub reasons: Vec<ModerationReasonCode>,
    pub report_count: i32,
    pub created_at: String,
    pub due_at: String,
    #[schema(required = true)]
    pub claimed_by: Option<ModerationCaseClaimedBy>,
    pub content: String,
    pub content_version: String,
    #[schema(required = true)]
    pub author: Option<ModerationPerson>,
    pub reports: Vec<ModerationGetModCasesIdAnswerReportsItem>,
    pub history: Vec<ModerationGetModCasesIdAnswerHistoryItem>,
    pub actions: Vec<ModerationGetModCasesIdAnswerActionsItem>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostModCasesIdClaimRequest {
    pub token: Option<String>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationPostModCasesIdClaimAnswer {
    pub token: String,
    pub until: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostModCasesIdReleaseRequest {
    pub token: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostModCasesIdDecideRequest {
    pub token: String,
    pub content_version: String,
    pub action: ModerationGetModCasesIdAnswerActionsItem,
    pub reason: Option<ModerationReasonCode>,
    pub note: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostAdminTakedownsRequest {
    pub case_id: String,
    pub target_type: ModerationTargetType,
    pub target_id: String,
    pub legal_reason: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModerationKindX {
    Suspend,
    Ban,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationGetAdminUsersIdSanctionsAnswerItemsItem {
    pub id: String,
    pub kind: ModerationKindX,
    pub reason: String,
    pub starts_at: String,
    #[schema(required = true)]
    pub ends_at: Option<String>,
    #[schema(required = true)]
    pub revoked_at: Option<String>,
    pub by: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationGetAdminUsersIdSanctionsAnswer {
    pub items: Vec<ModerationGetAdminUsersIdSanctionsAnswerItemsItem>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationPostAdminUsersIdSanctionsRequest {
    pub kind: ModerationKindX,
    pub until: Option<String>,
    pub reason: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct ModerationPostAdminUsersIdSanctionsAnswer {
    pub id: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModerationDeleteAdminSanctionsIdRequest {
    pub reason: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/reports",
    request_body = ModerationPostReportsRequest,
    responses((status = 202))
)]
pub async fn post_reports(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/takedown-requests",
    request_body = ModerationPostTakedownRequestsRequest,
    responses((status = 202))
)]
pub async fn post_takedown_requests(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/mod/cases",
    params(
        ("kind" = Option<ModerationKind>, Query),
        ("state" = Option<ModerationState>, Query),
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = ModerationGetModCasesAnswer))
)]
pub async fn get_mod_cases(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/mod/cases/{id}",
    responses((status = 200, body = ModerationGetModCasesIdAnswer))
)]
pub async fn get_mod_cases_id(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/mod/cases/{id}/claim",
    request_body = ModerationPostModCasesIdClaimRequest,
    responses((status = 200, body = ModerationPostModCasesIdClaimAnswer))
)]
pub async fn post_mod_cases_id_claim(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/mod/cases/{id}/release",
    request_body = ModerationPostModCasesIdReleaseRequest,
    responses((status = 204))
)]
pub async fn post_mod_cases_id_release(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/mod/cases/{id}/decide",
    request_body = ModerationPostModCasesIdDecideRequest,
    responses((status = 204))
)]
pub async fn post_mod_cases_id_decide(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/takedowns",
    request_body = ModerationPostAdminTakedownsRequest,
    responses((status = 204))
)]
pub async fn post_admin_takedowns(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}/sanctions",
    responses((status = 200, body = ModerationGetAdminUsersIdSanctionsAnswer))
)]
pub async fn get_admin_users_id_sanctions(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/sanctions",
    request_body = ModerationPostAdminUsersIdSanctionsRequest,
    responses((status = 201, body = ModerationPostAdminUsersIdSanctionsAnswer))
)]
pub async fn post_admin_users_id_sanctions(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/sanctions/{id}",
    request_body = ModerationDeleteAdminSanctionsIdRequest,
    responses((status = 204))
)]
pub async fn delete_admin_sanctions_id(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("moderation"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    post_reports,
    post_takedown_requests,
    get_mod_cases,
    get_mod_cases_id,
    post_mod_cases_id_claim,
    post_mod_cases_id_release,
    post_mod_cases_id_decide,
    post_admin_takedowns,
    get_admin_users_id_sanctions,
    post_admin_users_id_sanctions,
    delete_admin_sanctions_id,
))]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/reports", post(post_reports))
        .route("/takedown-requests", post(post_takedown_requests))
        .route("/mod/cases", get(get_mod_cases))
        .route("/mod/cases/{id}", get(get_mod_cases_id))
        .route("/mod/cases/{id}/claim", post(post_mod_cases_id_claim))
        .route("/mod/cases/{id}/release", post(post_mod_cases_id_release))
        .route("/mod/cases/{id}/decide", post(post_mod_cases_id_decide))
        .route("/admin/takedowns", post(post_admin_takedowns))
        .route("/admin/users/{id}/sanctions", get(get_admin_users_id_sanctions).post(post_admin_users_id_sanctions))
        .route("/admin/sanctions/{id}", delete(delete_admin_sanctions_id))
}

pub(crate) const fn declared() -> ModuleDef {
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
