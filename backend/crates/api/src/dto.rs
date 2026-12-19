//! API data transfer objects. All inputs are parsed into domain value
//! objects at the boundary ("parse, don't validate").

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserResponse {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl From<ttvc_domain::User> for UserResponse {
    fn from(u: ttvc_domain::User) -> Self {
        Self {
            id: u.id.as_uuid(),
            email: u.email,
            role: u.role.as_str().to_string(),
            display_name: u.display_name,
            avatar_url: u.avatar_url,
            created_at: u.created_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuthResponse {
    pub access_token: String,
    pub user: UserResponse,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RefreshResponse {
    pub access_token: String,
}

// ---------------------------------------------------------------------------
// Stories & chapters
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateStoryRequest {
    pub kind: String,
    pub title: String,
    pub synopsis: String,
    pub cover_url: Option<String>,
    pub primary_genre_id: Uuid,
    #[serde(default)]
    pub secondary_genre_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateStoryRequest {
    pub title: Option<String>,
    pub synopsis: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GenreRef {
    pub slug: String,
    pub name: String,
    pub is_primary: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StoryResponse {
    pub id: Uuid,
    pub author_id: Uuid,
    pub author_name: Option<String>,
    pub kind: String,
    pub title: String,
    pub synopsis: String,
    pub cover_url: Option<String>,
    pub status: String,
    pub view_count: i64,
    pub like_count: i64,
    pub chapter_count: i64,
    pub rating_avg: f64,
    pub rating_count: i64,
    #[serde(default)]
    pub genres: Vec<GenreRef>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl From<ttvc_domain::Story> for StoryResponse {
    fn from(s: ttvc_domain::Story) -> Self {
        Self {
            id: s.id.as_uuid(),
            author_id: s.author_id.as_uuid(),
            author_name: None,
            kind: s.kind.as_str().to_string(),
            title: s.title,
            synopsis: s.synopsis,
            cover_url: s.cover_url,
            status: s.status.as_str().to_string(),
            view_count: s.view_count,
            like_count: 0,
            chapter_count: 0,
            rating_avg: s.rating_avg,
            rating_count: s.rating_count,
            genres: vec![],
            tags: vec![],
            published_at: s.published_at,
            created_at: s.created_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateChapterRequest {
    pub number: i32,
    pub title: String,
    #[serde(default)]
    pub paragraphs: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChapterResponse {
    pub id: Uuid,
    pub story_id: Uuid,
    pub number: i32,
    pub title: String,
    pub view_count: i64,
}

impl From<ttvc_domain::Chapter> for ChapterResponse {
    fn from(c: ttvc_domain::Chapter) -> Self {
        Self {
            id: c.id.as_uuid(),
            story_id: c.story_id.as_uuid(),
            number: c.number,
            title: c.title,
            view_count: c.view_count,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ParagraphResponse {
    pub id: Uuid,
    pub position: i32,
    pub content: String,
}

impl From<ttvc_domain::Paragraph> for ParagraphResponse {
    fn from(p: ttvc_domain::Paragraph) -> Self {
        Self {
            id: p.id.as_uuid(),
            position: p.position,
            content: p.content,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChapterDetailResponse {
    pub chapter: ChapterResponse,
    pub paragraphs: Vec<ParagraphResponse>,
}

// ---------------------------------------------------------------------------
// Taxonomy
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct GenreResponse {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub story_count: i64,
    /// Second (and final) level — the tree is exactly 2 levels deep,
    /// so children are a flat, non-recursive type.
    pub children: Vec<GenreChildResponse>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GenreChildResponse {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub story_count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TagResponse {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub usage_count: i64,
}

impl From<ttvc_domain::Tag> for TagResponse {
    fn from(t: ttvc_domain::Tag) -> Self {
        Self {
            id: t.id.as_uuid(),
            name: t.name,
            slug: t.slug,
            usage_count: t.usage_count,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetTagsRequest {
    pub tags: Vec<String>,
}

// ---------------------------------------------------------------------------
// Comments
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCommentRequest {
    pub content: String,
    pub paragraph_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CommentResponse {
    pub id: Uuid,
    pub user_id: Uuid,
    pub story_id: Uuid,
    pub paragraph_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

impl From<ttvc_domain::Comment> for CommentResponse {
    fn from(c: ttvc_domain::Comment) -> Self {
        Self {
            id: c.id.as_uuid(),
            user_id: c.user_id.as_uuid(),
            story_id: c.story_id.as_uuid(),
            paragraph_id: c.paragraph_id.map(|p| p.as_uuid()),
            parent_id: c.parent_id.map(|p| p.as_uuid()),
            content: c.content,
            created_at: c.created_at,
        }
    }
}

// ---------------------------------------------------------------------------
// Interactions
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct RateRequest {
    pub stars: i16,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RatingStatsResponse {
    pub avg: f64,
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LikeResponse {
    pub liked: bool,
    pub count: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FavoriteRequest {
    pub collection: String,
}

// ---------------------------------------------------------------------------
// Studio
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct DayViewsResponse {
    pub day: String,
    pub views: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StudioStatsResponse {
    pub total_stories: i64,
    pub total_views: i64,
    pub total_likes: i64,
    pub total_comments: i64,
    pub views_by_day: Vec<DayViewsResponse>,
}

// ---------------------------------------------------------------------------
// Admin
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct ReportResponse {
    pub id: Uuid,
    pub reporter_id: Uuid,
    pub target_type: String,
    pub target_id: String,
    pub reason: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

impl From<ttvc_domain::Report> for ReportResponse {
    fn from(r: ttvc_domain::Report) -> Self {
        Self {
            id: r.id.as_uuid(),
            reporter_id: r.reporter_id.as_uuid(),
            target_type: r.target_type,
            target_id: r.target_id,
            reason: r.reason,
            status: r.status.as_str().to_string(),
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResolveReportRequest {
    /// dismiss | hide_content | warn_user | ban_user (ban_user: admin only)
    pub action: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetRoleRequest {
    /// reader | author | moderator | admin
    pub role: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BanRequest {
    /// Days of ban; omit for permanent.
    pub days: Option<i64>,
}

// ---------------------------------------------------------------------------
// Query params
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
pub struct StoryListQuery {
    pub q: Option<String>,
    pub kind: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct PageQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct ReportListQuery {
    pub status: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct RankingQuery {
    pub limit: Option<i64>,
}
