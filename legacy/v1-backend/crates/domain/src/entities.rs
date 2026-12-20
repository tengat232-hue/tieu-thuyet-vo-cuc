//! Domain entities and business rules.
//!
//! Entities are plain data + behavior. Persistence lives in `ports`/`adapters`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::ids::*;

// ---------------------------------------------------------------------------
// Roles & actors
// ---------------------------------------------------------------------------

/// RBAC role. Rank order: reader < author < moderator < admin.
/// Higher roles inherit all capabilities of lower roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Reader,
    Author,
    Moderator,
    Admin,
}

impl Role {
    /// Numeric rank for hierarchy checks.
    pub fn rank(&self) -> u8 {
        match self {
            Role::Reader => 0,
            Role::Author => 1,
            Role::Moderator => 2,
            Role::Admin => 3,
        }
    }

    /// True when `self` has at least the capabilities of `required`.
    pub fn satisfies(&self, required: Role) -> bool {
        self.rank() >= required.rank()
    }

    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "reader" => Ok(Role::Reader),
            "author" => Ok(Role::Author),
            "moderator" => Ok(Role::Moderator),
            "admin" => Ok(Role::Admin),
            _ => Err(AppError::BadRequest("vai trò không hợp lệ".into())),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Reader => "reader",
            Role::Author => "author",
            Role::Moderator => "moderator",
            Role::Admin => "admin",
        }
    }
}

/// The authenticated caller, attached to every protected request.
#[derive(Debug, Clone, Copy)]
pub struct Actor {
    pub user_id: UserId,
    pub role: Role,
}

impl Actor {
    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }

    /// Enforce a minimum role, else 403.
    pub fn require_role(&self, required: Role) -> Result<(), AppError> {
        if self.role.satisfies(required) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub email: String,
    pub password_hash: String,
    pub role: Role,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub banned_until: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl User {
    /// A banned user cannot authenticate until the ban expires.
    pub fn is_banned(&self) -> bool {
        self.banned_until
            .map(|until| until > Utc::now())
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------
// Stories / chapters / paragraphs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoryKind {
    Novel,
    Webnovel,
    Manga,
    Comic,
    Pdf,
    Images,
}

impl StoryKind {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "novel" => Ok(StoryKind::Novel),
            "webnovel" => Ok(StoryKind::Webnovel),
            "manga" => Ok(StoryKind::Manga),
            "comic" => Ok(StoryKind::Comic),
            "pdf" => Ok(StoryKind::Pdf),
            "images" => Ok(StoryKind::Images),
            _ => Err(AppError::BadRequest("định dạng truyện không hợp lệ".into())),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            StoryKind::Novel => "novel",
            StoryKind::Webnovel => "webnovel",
            StoryKind::Manga => "manga",
            StoryKind::Comic => "comic",
            StoryKind::Pdf => "pdf",
            StoryKind::Images => "images",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoryStatus {
    Draft,
    Pending,
    Approved,
    Rejected,
    Hidden,
}

impl StoryStatus {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "draft" => Ok(StoryStatus::Draft),
            "pending" => Ok(StoryStatus::Pending),
            "approved" => Ok(StoryStatus::Approved),
            "rejected" => Ok(StoryStatus::Rejected),
            "hidden" => Ok(StoryStatus::Hidden),
            _ => Err(AppError::BadRequest("trạng thái không hợp lệ".into())),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            StoryStatus::Draft => "draft",
            StoryStatus::Pending => "pending",
            StoryStatus::Approved => "approved",
            StoryStatus::Rejected => "rejected",
            StoryStatus::Hidden => "hidden",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Story {
    pub id: StoryId,
    pub author_id: UserId,
    pub kind: StoryKind,
    pub title: String,
    pub synopsis: String,
    pub cover_url: Option<String>,
    pub status: StoryStatus,
    pub view_count: i64,
    pub rating_avg: f64,
    pub rating_count: i64,
    pub published_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl Story {
    /// Visibility rule (SEC-01): only approved stories are public.
    /// Non-approved stories are visible to the owner, moderators, and admins.
    pub fn is_visible_to(&self, actor: Option<&Actor>) -> bool {
        if self.status == StoryStatus::Approved {
            return true;
        }
        match actor {
            Some(a) => a.is_admin() || a.role == Role::Moderator || a.user_id == self.author_id,
            None => false,
        }
    }

    /// Ownership rule: admins bypass, everyone else must own the story.
    pub fn check_owner(&self, actor: &Actor) -> Result<bool, AppError> {
        if actor.is_admin() {
            return Ok(true); // bypass — caller must write an audit log
        }
        if self.author_id == actor.user_id {
            Ok(true)
        } else {
            Err(AppError::Forbidden)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    pub id: ChapterId,
    pub story_id: StoryId,
    pub number: i32,
    pub title: String,
    pub view_count: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paragraph {
    pub id: ParagraphId,
    pub chapter_id: ChapterId,
    pub position: i32,
    pub content: String,
}

// ---------------------------------------------------------------------------
// Taxonomy: genres & tags
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Genre {
    pub id: GenreId,
    pub name: String,
    pub slug: String,
    pub parent_id: Option<GenreId>,
    pub description: Option<String>,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagStatus {
    Active,
    Banned,
    Merged,
}

impl TagStatus {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "active" => Ok(TagStatus::Active),
            "banned" => Ok(TagStatus::Banned),
            "merged" => Ok(TagStatus::Merged),
            _ => Err(AppError::BadRequest("trạng thái nhãn không hợp lệ".into())),
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            TagStatus::Active => "active",
            TagStatus::Banned => "banned",
            TagStatus::Merged => "merged",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tag {
    pub id: TagId,
    pub name: String,
    pub slug: String,
    pub usage_count: i64,
    pub status: TagStatus,
}

// ---------------------------------------------------------------------------
// Social: comments, likes, ratings, favorites, votes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommentStatus {
    Visible,
    Hidden,
    Pending,
}

impl CommentStatus {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "visible" => Ok(CommentStatus::Visible),
            "hidden" => Ok(CommentStatus::Hidden),
            "pending" => Ok(CommentStatus::Pending),
            _ => Err(AppError::BadRequest("trạng thái bình luận không hợp lệ".into())),
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            CommentStatus::Visible => "visible",
            CommentStatus::Hidden => "hidden",
            CommentStatus::Pending => "pending",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comment {
    pub id: CommentId,
    pub user_id: UserId,
    pub story_id: StoryId,
    pub paragraph_id: Option<ParagraphId>,
    pub parent_id: Option<CommentId>,
    pub content: String,
    pub status: CommentStatus,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatingStats {
    pub avg: f64,
    pub count: i64,
}

// ---------------------------------------------------------------------------
// Moderation & audit
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportStatus {
    Open,
    Reviewing,
    Resolved,
    Dismissed,
}

impl ReportStatus {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "open" => Ok(ReportStatus::Open),
            "reviewing" => Ok(ReportStatus::Reviewing),
            "resolved" => Ok(ReportStatus::Resolved),
            "dismissed" => Ok(ReportStatus::Dismissed),
            _ => Err(AppError::BadRequest("trạng thái báo cáo không hợp lệ".into())),
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            ReportStatus::Open => "open",
            ReportStatus::Reviewing => "reviewing",
            ReportStatus::Resolved => "resolved",
            ReportStatus::Dismissed => "dismissed",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub id: ReportId,
    pub reporter_id: UserId,
    pub target_type: String,
    pub target_id: String,
    pub reason: String,
    pub status: ReportStatus,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_hierarchy() {
        assert!(Role::Admin.satisfies(Role::Author));
        assert!(Role::Moderator.satisfies(Role::Author));
        assert!(!Role::Reader.satisfies(Role::Author));
    }

    #[test]
    fn draft_story_hidden_from_public() {
        let story = Story {
            id: StoryId::new(),
            author_id: UserId::new(),
            kind: StoryKind::Novel,
            title: "x".into(),
            synopsis: String::new(),
            cover_url: None,
            status: StoryStatus::Draft,
            view_count: 0,
            rating_avg: 0.0,
            rating_count: 0,
            published_at: None,
            created_at: Utc::now(),
        };
        assert!(!story.is_visible_to(None));
        let owner = Actor { user_id: story.author_id, role: Role::Author };
        assert!(story.is_visible_to(Some(&owner)));
    }
}
