//! API types of community (CN-03). An answer holds every field, and
//! exactly the fields that may be `null` are `Option` with
//! `required = true`. A request refuses a field it does not know.

use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::CommentState;

/// How a comment list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommentSort {
    Top,
    New,
}

/// A person as a comment names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersonDto {
    pub id: Uuid,
    pub handle: String,
    pub display_name: String,
}

/// One comment. `author` and `body` are `null` unless it is visible;
/// `replies` holds the first 2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommentDto {
    pub id: Uuid,
    pub state: CommentState,
    #[schema(required = true)]
    pub author: Option<PersonDto>,
    pub is_author_reply: bool,
    #[schema(required = true)]
    pub body: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    pub edited: bool,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    #[schema(required = true)]
    pub chapter_number: Option<u32>,
    pub reply_count: u32,
    #[schema(no_recursion)]
    pub replies: Vec<CommentDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommentPageDto {
    pub items: Vec<CommentDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

/// Visible comments of a chapter, by paragraph; the chapter itself is
/// under the empty name in the counts of CM-01.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CommentCountsDto {
    pub total: u32,
    pub paragraphs: std::collections::BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateCommentRequest {
    pub story_id: Uuid,
    pub chapter_id: Option<Uuid>,
    pub paragraph_id: Option<String>,
    pub parent_id: Option<Uuid>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchCommentRequest {
    pub body: String,
}

/// The reason words of a hide or restore; the same words as
/// `moderation::api::ReasonCode`, which this crate may not depend on
/// (moderation depends on community, INTEGRATION section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HideReason {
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

/// Hiding or restoring: `reason` is required for staff (CM-01 checks it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HideCommentRequest {
    pub reason: Option<HideReason>,
}

/// A comment in the author's inbox, with its story.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioCommentDto {
    #[serde(flatten)]
    pub comment: CommentDto,
    pub story: StudioCommentStoryDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StudioCommentStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioCommentPageDto {
    pub items: Vec<StudioCommentDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RatingRequest {
    pub score: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct FollowStateDto {
    pub following: bool,
}
