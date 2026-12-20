//! Database port. Every query in the system goes through this trait.
//!
//! Adding a new database (D1, Oracle, …) means implementing this trait —
//! no service code changes.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use ttvc_domain::*;

#[async_trait]
pub trait DbAdapter: Send + Sync {
    // --- users & auth ---
    async fn create_user(
        &self,
        email: &str,
        password_hash: &str,
        display_name: &str,
        role: Role,
    ) -> Result<User, AppError>;
    async fn find_user_by_email(&self, email: &str) -> Result<Option<User>, AppError>;
    async fn find_user_by_id(&self, id: UserId) -> Result<Option<User>, AppError>;
    async fn count_users(&self) -> Result<i64, AppError>;
    async fn count_admins(&self) -> Result<i64, AppError>;
    async fn list_users(&self, limit: i64, offset: i64) -> Result<Vec<User>, AppError>;
    async fn update_user_role(&self, id: UserId, role: Role) -> Result<User, AppError>;
    async fn set_user_ban(&self, id: UserId, banned_until: Option<DateTime<Utc>>) -> Result<User, AppError>;

    // --- refresh tokens ---
    async fn store_refresh_token(
        &self,
        user_id: UserId,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<(), AppError>;
    /// Returns the user the token belongs to, if the token is valid & unexpired.
    async fn find_refresh_token_user(&self, token_hash: &str) -> Result<Option<User>, AppError>;
    async fn revoke_refresh_token(&self, token_hash: &str) -> Result<(), AppError>;
    async fn revoke_all_refresh_tokens(&self, user_id: UserId) -> Result<(), AppError>;

    // --- stories ---
    async fn create_story(
        &self,
        author_id: UserId,
        kind: StoryKind,
        title: &str,
        synopsis: &str,
        cover_url: Option<&str>,
        primary_genre_id: GenreId,
        secondary_genre_ids: &[GenreId],
    ) -> Result<Story, AppError>;
    async fn find_story(&self, id: StoryId) -> Result<Option<Story>, AppError>;
    async fn update_story(
        &self,
        id: StoryId,
        title: Option<&str>,
        synopsis: Option<&str>,
        cover_url: Option<&str>,
    ) -> Result<Story, AppError>;
    async fn set_story_status(&self, id: StoryId, status: StoryStatus) -> Result<Story, AppError>;
    /// Public listing: only `approved` stories, newest first.
    async fn list_approved_stories(
        &self,
        q: Option<&str>,
        kind: Option<StoryKind>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Story>, AppError>;
    async fn list_stories_by_author(&self, author_id: UserId) -> Result<Vec<Story>, AppError>;
    async fn list_stories_by_status(&self, status: StoryStatus) -> Result<Vec<Story>, AppError>;
    async fn stories_by_genre(
        &self,
        genre_id: GenreId,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Story>, AppError>;
    async fn increment_story_views(&self, id: StoryId) -> Result<(), AppError>;

    // --- chapters & paragraphs ---
    async fn create_chapter(
        &self,
        story_id: StoryId,
        number: i32,
        title: &str,
        paragraphs: &[String],
    ) -> Result<Chapter, AppError>;
    async fn list_chapters(&self, story_id: StoryId) -> Result<Vec<Chapter>, AppError>;
    async fn find_chapter(&self, id: ChapterId) -> Result<Option<Chapter>, AppError>;
    async fn chapter_paragraphs(&self, chapter_id: ChapterId) -> Result<Vec<Paragraph>, AppError>;
    async fn increment_chapter_views(&self, id: ChapterId) -> Result<(), AppError>;
    async fn record_view(
        &self,
        story_id: StoryId,
        chapter_id: Option<ChapterId>,
        ip_hash: &str,
    ) -> Result<bool, AppError>;

    // --- genres & tags ---
    async fn list_genres(&self) -> Result<Vec<Genre>, AppError>;
    async fn find_genre_by_slug(&self, slug: &str) -> Result<Option<Genre>, AppError>;
    async fn genre_story_counts(&self) -> Result<HashMap<GenreId, i64>, AppError>;
    async fn story_genres(&self, story_id: StoryId) -> Result<Vec<(Genre, bool)>, AppError>;
    async fn popular_tags(&self, limit: i64) -> Result<Vec<Tag>, AppError>;
    async fn find_tag_by_name(&self, name: &str) -> Result<Option<Tag>, AppError>;
    async fn create_tag(&self, name: &str, slug: &str) -> Result<Tag, AppError>;
    async fn set_story_tags(&self, story_id: StoryId, tag_ids: &[TagId]) -> Result<Vec<Tag>, AppError>;
    async fn remove_story_tag(&self, story_id: StoryId, tag_id: TagId) -> Result<(), AppError>;
    async fn story_tags(&self, story_id: StoryId) -> Result<Vec<Tag>, AppError>;
    async fn bump_tag_usage(&self, tag_id: TagId, delta: i64) -> Result<(), AppError>;

    // --- comments ---
    async fn create_comment(
        &self,
        user_id: UserId,
        story_id: StoryId,
        paragraph_id: Option<ParagraphId>,
        parent_id: Option<CommentId>,
        content: &str,
    ) -> Result<Comment, AppError>;
    async fn list_story_comments(
        &self,
        story_id: StoryId,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Comment>, AppError>;
    async fn list_paragraph_comments(
        &self,
        paragraph_id: ParagraphId,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Comment>, AppError>;
    async fn find_comment(&self, id: CommentId) -> Result<Option<Comment>, AppError>;
    async fn hide_comment(&self, id: CommentId) -> Result<(), AppError>;
    async fn count_story_comments(&self, story_id: StoryId) -> Result<i64, AppError>;

    // --- likes / ratings / favorites ---
    async fn like_story(&self, user_id: UserId, story_id: StoryId) -> Result<(), AppError>;
    async fn count_story_likes(&self, story_id: StoryId) -> Result<i64, AppError>;
    async fn rate_story(&self, user_id: UserId, story_id: StoryId, stars: i16) -> Result<(), AppError>;
    async fn rating_stats(&self, story_id: StoryId) -> Result<RatingStats, AppError>;
    async fn add_favorite(
        &self,
        user_id: UserId,
        story_id: StoryId,
        collection: &str,
    ) -> Result<(), AppError>;

    // --- rankings ---
    async fn top_by_views(&self, limit: i64) -> Result<Vec<Story>, AppError>;
    async fn top_by_rating(&self, limit: i64, min_ratings: i64) -> Result<Vec<Story>, AppError>;

    // --- studio ---
    async fn views_by_day(&self, author_id: UserId, days: i64) -> Result<Vec<(String, i64)>, AppError>;

    // --- reports & moderation ---
    async fn list_reports(
        &self,
        status: Option<ReportStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Report>, AppError>;
    async fn find_report(&self, id: ReportId) -> Result<Option<Report>, AppError>;
    async fn resolve_report(&self, id: ReportId, status: ReportStatus) -> Result<Report, AppError>;

    // --- audit ---
    async fn insert_audit_log(
        &self,
        actor_id: UserId,
        action: &str,
        metadata: serde_json::Value,
    ) -> Result<(), AppError>;
}
