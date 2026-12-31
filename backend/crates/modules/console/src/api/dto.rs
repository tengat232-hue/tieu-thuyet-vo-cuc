//! API types of the control room (CN-03). An answer holds every field,
//! and exactly the fields that may be `null` are `Option` with
//! `required = true`; `null` in the KPIs means this source failed.

use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KpisDto {
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
    #[schema(required = true)]
    pub readers_online: Option<u32>,
    #[schema(required = true)]
    pub reads_today: Option<u64>,
    #[schema(required = true)]
    pub new_chapters_today: Option<u32>,
    #[schema(required = true)]
    pub open_cases: Option<u32>,
    #[schema(required = true)]
    pub overdue_cases: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ReadsPointDto {
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
    #[schema(required = true)]
    pub value: Option<u32>,
}

/// 96 points, one every 15 minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Reads24hDto {
    pub points: Vec<ReadsPointDto>,
}

/// Which test of unusual traffic a story failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnusualTestDto {
    Burst,
    Diversity,
    Jump,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnusualItemDto {
    pub story_id: Uuid,
    pub title: String,
    /// The Vietnam day, `2027-01-15`.
    pub day: String,
    pub test: UnusualTestDto,
    pub reads: u32,
    #[schema(required = true)]
    pub ratio: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct UnusualListDto {
    pub items: Vec<UnusualItemDto>,
}

/// Where an activity item comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivitySourceDto {
    Decision,
    Audit,
    Chapter,
    Account,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ActivityItemDto {
    pub source: ActivitySourceDto,
    pub id: String,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
    #[schema(required = true)]
    pub actor: Option<String>,
    pub action: String,
    #[schema(required = true)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDto {
    pub items: Vec<ActivityItemDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}
