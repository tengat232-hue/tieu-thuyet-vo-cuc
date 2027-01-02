//! API types of notify (CN-03). An answer holds every field, and
//! exactly the fields that may be `null` are `Option` with
//! `required = true`. A request refuses a field it does not know.

use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// The kind of a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKindDto {
    NewChapters,
    Decision,
    System,
}

/// One notice. `text` is the reason of a decision or the message of a
/// system notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct NoticeDto {
    pub id: Uuid,
    pub kind: NoticeKindDto,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
    pub read: bool,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub path: Option<String>,
    #[schema(required = true)]
    pub first: Option<u32>,
    #[schema(required = true)]
    pub last: Option<u32>,
    #[schema(required = true)]
    pub action: Option<String>,
    #[schema(required = true)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticePageDto {
    pub items: Vec<NoticeDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct UnreadCountDto {
    pub count: u32,
}

/// Mark notices read: these ids, or everything up to this one. There is
/// no "all": the page names the newest one it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadNotificationsRequest {
    pub ids: Option<Vec<Uuid>>,
    pub up_to: Option<Uuid>,
}
