//! API types of library (LB-01 names; Release 0.9 step 3).

use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

// The flags are the API shape (LB-01), not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItemDto {
    pub story_id: Uuid,
    pub slug: String,
    pub title: String,
    pub author: String,
    pub published_chapter_count: u32,
    /// False when the story is hidden: the shelf says "không còn khả dụng".
    pub visible: bool,
    pub in_reading: bool,
    pub is_favorite: bool,
    pub following: bool,
    pub chapter_number: Option<u32>,
    pub paragraph_id: Option<String>,
    /// Published chapters minus the highest chapter read, never below 0.
    pub new_chapters: u32,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LibraryListDto {
    pub items: Vec<LibraryItemDto>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PutLibraryRequest {
    pub in_reading: Option<bool>,
    pub is_favorite: Option<bool>,
    pub following: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PutProgressRequest {
    pub chapter_number: u32,
    pub paragraph_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    pub story_id: Uuid,
    pub chapter_number: u32,
    pub paragraph_id: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

/// The one personal call per story page (CN-03 shape; 0.9 sends the read
/// chapter numbers as a list instead of the bitmap, and rating/follow-author
/// belong to community, still to come).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryStateDto {
    pub in_reading: bool,
    pub is_favorite: bool,
    pub following: bool,
    pub following_author: bool,
    pub my_rating: Option<u8>,
    pub chapter_number: Option<u32>,
    pub paragraph_id: Option<String>,
    pub read_chapters: Vec<u32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateBookmarkRequest {
    pub chapter_id: Uuid,
    pub paragraph_id: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkDto {
    pub id: Uuid,
    pub story_id: Uuid,
    pub slug: String,
    pub title: String,
    pub chapter_id: Uuid,
    pub chapter_number: u32,
    pub paragraph_id: Option<String>,
    pub note: String,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BookmarkListDto {
    pub items: Vec<BookmarkDto>,
}
