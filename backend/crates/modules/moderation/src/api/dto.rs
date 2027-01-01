//! API types of moderation (CN-03). An answer holds every field, and
//! exactly the fields that may be `null` are `Option` with
//! `required = true`. A request refuses a field it does not know.

use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::ReasonCode;

/// What a report or a case is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TargetTypeDto {
    Story,
    Chapter,
    Comment,
    User,
}

/// The kind of a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaseKindDto {
    StoryReview,
    ContentReport,
    UserReport,
    Copyright,
}

/// The state of a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaseStateDto {
    Open,
    InReview,
    Resolved,
    Dismissed,
}

/// What a reviewer may decide; a takedown is its own route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecideActionDto {
    Approve,
    Reject,
    Hide,
    Restore,
    Dismiss,
}

/// The kind of a sanction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SanctionKindDto {
    Suspend,
    Ban,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportRequest {
    pub target_type: TargetTypeDto,
    pub target_id: Uuid,
    pub reason: ReasonCode,
    pub details: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakedownRequest {
    pub claimant_name: String,
    pub claimant_email: String,
    pub work_title: String,
    pub urls: Vec<String>,
    pub statement: String,
    pub captcha: String,
}

/// Who holds the lease of a case, and until when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClaimedByDto {
    pub display_name: String,
    #[schema(value_type = String, format = DateTime)]
    pub until: Timestamp,
}

/// One case in the queue, ordered by `dueAt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseDto {
    pub id: Uuid,
    pub kind: CaseKindDto,
    pub state: CaseStateDto,
    pub target_type: TargetTypeDto,
    pub title: String,
    pub reasons: Vec<ReasonCode>,
    pub report_count: u32,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub due_at: Timestamp,
    #[schema(required = true)]
    pub claimed_by: Option<ClaimedByDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CasePageDto {
    pub items: Vec<CaseDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    pub open_count: u32,
}

/// A person as a case names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModerationPersonDto {
    pub id: Uuid,
    pub handle: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CaseReportDto {
    pub reason: ReasonCode,
    #[schema(required = true)]
    pub details: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CaseHistoryDto {
    pub action: String,
    #[schema(required = true)]
    pub reason: Option<ReasonCode>,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
}

/// One case with what is decided about. `contentVersion` goes back as
/// it came; the page reads nothing from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaseDetailDto {
    #[serde(flatten)]
    pub case: CaseDto,
    pub content: String,
    pub content_version: String,
    #[schema(required = true)]
    pub author: Option<ModerationPersonDto>,
    pub reports: Vec<CaseReportDto>,
    pub history: Vec<CaseHistoryDto>,
    pub actions: Vec<DecideActionDto>,
}

/// Claim a case, or extend the own lease with its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimRequest {
    pub token: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ClaimResponse {
    pub token: Uuid,
    #[schema(value_type = String, format = DateTime)]
    pub until: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseRequest {
    pub token: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DecideRequest {
    pub token: Uuid,
    pub content_version: String,
    pub action: DecideActionDto,
    pub reason: Option<ReasonCode>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminTakedownRequest {
    pub case_id: Uuid,
    pub target_type: TargetTypeDto,
    pub target_id: Uuid,
    pub legal_reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SanctionDto {
    pub id: Uuid,
    pub kind: SanctionKindDto,
    pub reason: String,
    #[schema(value_type = String, format = DateTime)]
    pub starts_at: Timestamp,
    #[schema(value_type = Option<String>, format = DateTime, required = true)]
    pub ends_at: Option<Timestamp>,
    #[schema(value_type = Option<String>, format = DateTime, required = true)]
    pub revoked_at: Option<Timestamp>,
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SanctionListDto {
    pub items: Vec<SanctionDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSanctionRequest {
    pub kind: SanctionKindDto,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub until: Option<Timestamp>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CreateSanctionResponse {
    pub id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteSanctionRequest {
    pub reason: String,
}
