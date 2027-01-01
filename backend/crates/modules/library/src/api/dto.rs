//! API types of library (CN-02). An answer holds every field, and
//! exactly the fields that may be `null` are `Option` with
//! `required = true`.

use catalog::api::dto::ListedStoryDto;
use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// One book on the shelf. `story` is `null` when it is no longer
/// available; `title` stays, so the shelf can still name it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItemDto {
    pub story_id: Uuid,
    pub title: String,
    #[schema(required = true)]
    pub story: Option<ListedStoryDto>,
    pub in_reading: bool,
    pub is_favorite: bool,
    #[schema(value_type = Option<String>, format = DateTime, required = true)]
    pub last_read_at: Option<Timestamp>,
    #[schema(required = true)]
    pub chapter_number: Option<u32>,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    pub read_count: u32,
    pub new_chapters: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShelfListDto {
    pub items: Vec<ShelfItemDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

/// The living shelf: at most 5.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct RecentShelfDto {
    pub items: Vec<ShelfItemDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PutLibraryRequest {
    pub in_reading: Option<bool>,
    pub is_favorite: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PutProgressRequest {
    pub chapter_number: u32,
    pub paragraph_id: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MergeProgressItem {
    pub story_id: Uuid,
    pub chapter_number: u32,
    pub paragraph_id: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub at: Timestamp,
}

/// Guest progress merged after login, at most 200 items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MergeProgressRequest {
    pub items: Vec<MergeProgressItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MergeProgressResponse {
    /// The stories that were not taken, by id.
    pub skipped: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BookmarkStoryDto {
    pub id: Uuid,
    #[schema(required = true)]
    pub slug: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkDto {
    pub id: Uuid,
    pub story: BookmarkStoryDto,
    pub chapter_number: u32,
    pub chapter_title: String,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    #[schema(required = true)]
    pub note: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkListDto {
    pub items: Vec<BookmarkDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateBookmarkRequest {
    pub chapter_id: Uuid,
    pub paragraph_id: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CreateBookmarkResponse {
    pub id: Uuid,
}
