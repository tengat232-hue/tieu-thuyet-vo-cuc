//! API types of catalog (CN-02). The three routes of M0 keep their M0
//! answers byte for byte until CT-01: the new fields are named here, are
//! not `required`, and are not sent while they have no value. Everywhere
//! else an answer holds every field, and exactly the fields that may be
//! `null` are `Option` with `required = true`.

use kernel::{BlockDocument, Timestamp};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::read::{AuthorRef, ListedStory, PublicChapter, PublicStory, StoryProgress};

/// Three cover addresses and the dominant colour `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CoverDto {
    pub s: String,
    pub m: String,
    pub l: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthorDto {
    pub user_id: Uuid,
    pub pen_name: String,
    /// `null` for an author made by `add-story`, who has no account.
    /// Not sent by the M0 routes yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
}

impl From<AuthorRef> for AuthorDto {
    fn from(a: AuthorRef) -> Self {
        Self {
            user_id: a.user_id.as_uuid(),
            pen_name: a.pen_name,
            handle: None,
        }
    }
}

/// A genre or a tag as a story page names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct NameDto {
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterItemDto {
    pub number: u32,
    pub title: String,
    #[schema(value_type = String, format = DateTime)]
    pub published_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub author: AuthorDto,
    #[schema(value_type = String)]
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub word_count: u64,
    #[schema(value_type = String, format = DateTime)]
    pub last_chapter_at: Timestamp,
    pub chapters: Vec<ChapterItemDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<CoverDto>,
    #[schema(value_type = Vec<NameDto>, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genres: Option<Vec<NameDto>>,
    #[schema(value_type = Vec<NameDto>, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<NameDto>>,
    #[schema(value_type = String, format = DateTime, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_published_at: Option<Timestamp>,
    #[schema(value_type = i64, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_reads: Option<i64>,
    #[schema(value_type = i64, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follower_count: Option<i64>,
    #[schema(value_type = i64, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_avg: Option<f64>,
    #[schema(value_type = i64, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_count: Option<i64>,
    /// An answer with `redirect` holds nothing else (an old slug).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
}

impl From<PublicStory> for StoryDto {
    fn from(s: PublicStory) -> Self {
        Self {
            id: s.id.as_uuid(),
            slug: s.slug,
            title: s.title,
            synopsis: s.synopsis,
            author: s.author.into(),
            progress: s.progress,
            published_chapter_count: s.published_chapter_count,
            word_count: s.word_count,
            last_chapter_at: s.last_chapter_at,
            chapters: s
                .chapters
                .into_iter()
                .map(|c| ChapterItemDto {
                    number: c.number,
                    title: c.title,
                    published_at: c.published_at,
                })
                .collect(),
            cover: None,
            genres: None,
            tags: None,
            first_published_at: None,
            total_reads: None,
            follower_count: None,
            comment_count: None,
            rating_avg: None,
            rating_count: None,
            redirect: None,
        }
    }
}

/// `Card`: one story as every list shows it, written the same way
/// wherever it stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListedStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub author: AuthorDto,
    #[schema(value_type = String)]
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    #[schema(value_type = String, format = DateTime)]
    pub last_chapter_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<CoverDto>,
    #[schema(value_type = i64, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_reads: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_avg: Option<f64>,
    #[schema(value_type = i64, required = false)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_count: Option<i64>,
}

impl From<ListedStory> for ListedStoryDto {
    fn from(s: ListedStory) -> Self {
        Self {
            id: s.id.as_uuid(),
            slug: s.slug,
            title: s.title,
            author: s.author.into(),
            progress: s.progress,
            published_chapter_count: s.published_chapter_count,
            last_chapter_at: s.last_chapter_at,
            cover: None,
            total_reads: None,
            rating_avg: None,
            rating_count: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryListDto {
    pub items: Vec<ListedStoryDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// A page of cards, as the author page holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CardPageDto {
    pub items: Vec<ListedStoryDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterDto {
    pub id: Uuid,
    pub story_id: Uuid,
    pub story_slug: String,
    pub story_title: String,
    pub number: u32,
    pub title: String,
    #[schema(value_type = String, format = DateTime)]
    pub published_at: Timestamp,
    pub word_count: u32,
    pub content: BlockDocument,
    pub prev: Option<u32>,
    pub next: Option<u32>,
}

impl From<PublicChapter> for ChapterDto {
    fn from(c: PublicChapter) -> Self {
        Self {
            id: c.id.as_uuid(),
            story_id: c.story_id.as_uuid(),
            story_slug: c.story_slug,
            story_title: c.story_title,
            number: c.number,
            title: c.title,
            published_at: c.published_at,
            word_count: c.word_count,
            content: c.content,
            prev: c.prev,
            next: c.next,
        }
    }
}

/// One row of a chapter list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterRowDto {
    pub id: Uuid,
    pub number: u32,
    pub title: String,
    #[schema(value_type = String, format = DateTime)]
    pub published_at: Timestamp,
    pub word_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterListDto {
    pub items: Vec<ChapterRowDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MilestoneDto {
    pub number: u32,
    pub title: String,
}

/// The thread of a story: how many chapters, and its milestones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDto {
    pub chapter_count: u32,
    pub milestones: Vec<MilestoneDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GenreChildDto {
    pub id: i16,
    pub slug: String,
    pub name: String,
    pub story_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GenreDto {
    pub id: i16,
    pub slug: String,
    pub name: String,
    pub story_count: i64,
    pub children: Vec<GenreChildDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GenreListDto {
    pub items: Vec<GenreDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    pub slug: String,
    pub name: String,
    pub story_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TagListDto {
    pub items: Vec<TagDto>,
}

/// The public page of an author.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthorPageDto {
    pub user_id: Uuid,
    pub handle: String,
    pub pen_name: String,
    pub bio: String,
    pub total_reads: i64,
    pub follower_count: i64,
    pub stories: CardPageDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthorProfileRequest {
    pub pen_name: String,
    pub bio: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthorProfileDto {
    pub handle: String,
    pub pen_name: String,
    pub bio: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioMilestoneDto {
    pub chapter_id: Uuid,
    pub number: u32,
    pub title: String,
}

/// A story as its author sees it in Studio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    #[schema(required = true)]
    pub cover: Option<CoverDto>,
    pub progress: String,
    pub review_state: String,
    /// The text for the author when a story was refused.
    #[schema(required = true)]
    pub review_reason: Option<String>,
    pub genre_ids: Vec<i16>,
    pub tags: Vec<String>,
    pub milestones: Vec<StudioMilestoneDto>,
    pub published_chapter_count: u32,
    pub draft_count: u32,
    pub word_count: i64,
    pub follower_count: i64,
    pub author_follower_count: i64,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioStoryListDto {
    pub items: Vec<StudioStoryDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CreateStoryRequest {
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PatchStoryRequest {
    pub title: Option<String>,
    pub synopsis: Option<String>,
    pub progress: Option<String>,
    pub cover_media_id: Option<Uuid>,
    pub genre_ids: Option<Vec<i16>>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubmitResponse {
    pub review_state: String,
}

/// A chapter as its author sees it in Studio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioChapterDto {
    pub id: Uuid,
    pub story_id: Uuid,
    #[schema(required = true)]
    pub number: Option<u32>,
    pub title: String,
    pub state: String,
    pub content: BlockDocument,
    pub word_count: u32,
    pub has_draft: bool,
    pub version: i64,
}

/// A Studio chapter without its content, for lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioChapterRowDto {
    pub id: Uuid,
    pub story_id: Uuid,
    #[schema(required = true)]
    pub number: Option<u32>,
    pub title: String,
    pub state: String,
    pub word_count: u32,
    pub has_draft: bool,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioChapterListDto {
    pub items: Vec<StudioChapterRowDto>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CreateChapterRequest {
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OrderChapterRequest {
    pub chapter_id: Uuid,
    /// The draft before it, or `null` for the first place.
    pub after: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PatchChapterRequest {
    pub title: Option<String>,
    pub content: Option<BlockDocument>,
}

/// A block that was given a new id while saving: its place in the sent
/// document, from 0, and the id it now has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct NewBlockIdDto {
    pub block: u32,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PatchChapterResponse {
    pub version: i64,
    pub word_count: u32,
    pub new_ids: Vec<NewBlockIdDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PublishChapterResponse {
    pub number: u32,
    pub visible: bool,
    #[schema(required = true)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MilestoneRequestItem {
    pub chapter_id: Uuid,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportAcceptedDto {
    pub import_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportConfirmRequest {
    pub import_id: Uuid,
    pub encoding: String,
    pub chapters: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ImportCreatedDto {
    pub created: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewChapterDto {
    pub title: String,
    pub word_count: u32,
    /// The first 200 characters.
    pub start: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ImportPreviewDto {
    pub encoding: String,
    pub chapters: Vec<ImportPreviewChapterDto>,
}

/// The state of an import. The best guess comes first in `previews`;
/// there is more than one only if `sure` is false.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportStateDto {
    pub state: String,
    #[schema(required = true)]
    pub failure: Option<String>,
    pub sure: bool,
    pub skipped_images: u32,
    pub previews: Vec<ImportPreviewDto>,
}
