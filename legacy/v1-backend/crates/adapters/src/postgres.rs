//! PostgreSQL adapter — the default production `DbAdapter`.
//!
//! All queries use `sqlx::query_as` (runtime-checked). No string-interpolated
//! SQL anywhere: every user input goes through `.bind(...)`.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::{FromRow, PgPool};
use std::collections::HashMap;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;
use uuid::Uuid;

pub struct PostgresAdapter {
    pool: PgPool,
}

impl PostgresAdapter {
    pub async fn connect(database_url: &str) -> Result<Self, AppError> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url)
            .await
            .map_err(AppError::internal)?;
        Ok(Self { pool })
    }

    /// Run embedded migrations (`backend/migrations/`) at startup.
    pub async fn migrate(&self) -> Result<(), AppError> {
        sqlx::migrate!("../../migrations")
            .run(&self.pool)
            .await
            .map_err(AppError::internal)
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

// ---------------------------------------------------------------------------
// Row types (DB shape) + conversions to domain entities
// ---------------------------------------------------------------------------

#[derive(FromRow)]
struct UserRow {
    id: Uuid,
    email: String,
    password_hash: String,
    role: String,
    display_name: String,
    avatar_url: Option<String>,
    banned_until: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl TryFrom<UserRow> for User {
    type Error = AppError;
    fn try_from(r: UserRow) -> Result<Self, AppError> {
        Ok(User {
            id: UserId(r.id),
            email: r.email,
            password_hash: r.password_hash,
            role: Role::parse(&r.role).map_err(AppError::internal)?,
            display_name: r.display_name,
            avatar_url: r.avatar_url,
            banned_until: r.banned_until,
            created_at: r.created_at,
        })
    }
}

#[derive(FromRow)]
struct StoryRow {
    id: Uuid,
    author_id: Uuid,
    kind: String,
    title: String,
    synopsis: String,
    cover_url: Option<String>,
    status: String,
    view_count: i64,
    rating_avg: f64,
    rating_count: i32,
    published_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

impl TryFrom<StoryRow> for Story {
    type Error = AppError;
    fn try_from(r: StoryRow) -> Result<Self, AppError> {
        Ok(Story {
            id: StoryId(r.id),
            author_id: UserId(r.author_id),
            kind: StoryKind::parse(&r.kind).map_err(AppError::internal)?,
            title: r.title,
            synopsis: r.synopsis,
            cover_url: r.cover_url,
            status: StoryStatus::parse(&r.status).map_err(AppError::internal)?,
            view_count: r.view_count,
            rating_avg: r.rating_avg,
            rating_count: r.rating_count as i64,
            published_at: r.published_at,
            created_at: r.created_at,
        })
    }
}

const STORY_COLS: &str = "id, author_id, kind, title, synopsis, cover_url, status, view_count, rating_avg, rating_count, published_at, created_at";

#[derive(FromRow)]
struct ChapterRow {
    id: Uuid,
    story_id: Uuid,
    number: i32,
    title: String,
    view_count: i64,
    created_at: DateTime<Utc>,
}

impl From<ChapterRow> for Chapter {
    fn from(r: ChapterRow) -> Self {
        Chapter {
            id: ChapterId(r.id),
            story_id: StoryId(r.story_id),
            number: r.number,
            title: r.title,
            view_count: r.view_count,
            created_at: r.created_at,
        }
    }
}

#[derive(FromRow)]
struct ParagraphRow {
    id: Uuid,
    chapter_id: Uuid,
    position: i32,
    content: String,
}

impl From<ParagraphRow> for Paragraph {
    fn from(r: ParagraphRow) -> Self {
        Paragraph {
            id: ParagraphId(r.id),
            chapter_id: ChapterId(r.chapter_id),
            position: r.position,
            content: r.content,
        }
    }
}

#[derive(FromRow)]
struct GenreRow {
    id: Uuid,
    name: String,
    slug: String,
    parent_id: Option<Uuid>,
    description: Option<String>,
    sort_order: i32,
}

impl From<GenreRow> for Genre {
    fn from(r: GenreRow) -> Self {
        Genre {
            id: GenreId(r.id),
            name: r.name,
            slug: r.slug,
            parent_id: r.parent_id.map(GenreId),
            description: r.description,
            sort_order: r.sort_order,
        }
    }
}

#[derive(FromRow)]
struct TagRow {
    id: Uuid,
    name: String,
    slug: String,
    usage_count: i32,
    status: String,
}

impl TryFrom<TagRow> for Tag {
    type Error = AppError;
    fn try_from(r: TagRow) -> Result<Self, AppError> {
        Ok(Tag {
            id: TagId(r.id),
            name: r.name,
            slug: r.slug,
            usage_count: r.usage_count as i64,
            status: TagStatus::parse(&r.status).map_err(AppError::internal)?,
        })
    }
}

#[derive(FromRow)]
struct CommentRow {
    id: Uuid,
    user_id: Uuid,
    story_id: Uuid,
    paragraph_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    content: String,
    status: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<CommentRow> for Comment {
    type Error = AppError;
    fn try_from(r: CommentRow) -> Result<Self, AppError> {
        Ok(Comment {
            id: CommentId(r.id),
            user_id: UserId(r.user_id),
            story_id: StoryId(r.story_id),
            paragraph_id: r.paragraph_id.map(ParagraphId),
            parent_id: r.parent_id.map(CommentId),
            content: r.content,
            status: CommentStatus::parse(&r.status).map_err(AppError::internal)?,
            created_at: r.created_at,
        })
    }
}

#[derive(FromRow)]
struct ReportRow {
    id: Uuid,
    reporter_id: Uuid,
    target_type: String,
    target_id: String,
    reason: String,
    status: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<ReportRow> for Report {
    type Error = AppError;
    fn try_from(r: ReportRow) -> Result<Self, AppError> {
        Ok(Report {
            id: ReportId(r.id),
            reporter_id: UserId(r.reporter_id),
            target_type: r.target_type,
            target_id: r.target_id,
            reason: r.reason,
            status: ReportStatus::parse(&r.status).map_err(AppError::internal)?,
            created_at: r.created_at,
        })
    }
}

#[derive(FromRow)]
struct DayCountRow {
    day: String,
    c: i64,
}

#[derive(FromRow)]
struct GenreCountRow {
    genre_id: Uuid,
    c: i64,
}

fn rows_to<T, R>(rows: Vec<R>) -> Result<Vec<T>, AppError>
where
    R: TryInto<T, Error = AppError>,
{
    rows.into_iter().map(|r| r.try_into()).collect()
}

// ---------------------------------------------------------------------------
// DbAdapter implementation
// ---------------------------------------------------------------------------

#[async_trait]
impl DbAdapter for PostgresAdapter {
    // --- users & auth ---
    async fn create_user(
        &self,
        email: &str,
        password_hash: &str,
        display_name: &str,
        role: Role,
    ) -> Result<User, AppError> {
        let row: UserRow = sqlx::query_as(
            "INSERT INTO users (id, email, password_hash, display_name, role)
             VALUES ($1, $2, $3, $4, $5) RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(email)
        .bind(password_hash)
        .bind(display_name)
        .bind(role.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(|e| {
            if is_unique_violation(&e) {
                AppError::Conflict("email đã được đăng ký".into())
            } else {
                AppError::internal(e)
            }
        })?;
        row.try_into()
    }

    async fn find_user_by_email(&self, email: &str) -> Result<Option<User>, AppError> {
        let row: Option<UserRow> = sqlx::query_as("SELECT * FROM users WHERE email = $1")
            .bind(email)
            .fetch_optional(&self.pool)
            .await
            .map_err(AppError::internal)?;
        row.map(User::try_from).transpose()
    }

    async fn find_user_by_id(&self, id: UserId) -> Result<Option<User>, AppError> {
        let row: Option<UserRow> = sqlx::query_as("SELECT * FROM users WHERE id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(AppError::internal)?;
        row.map(User::try_from).transpose()
    }

    async fn count_users(&self) -> Result<i64, AppError> {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users")
            .fetch_one(&self.pool)
            .await
            .map_err(AppError::internal)
    }

    async fn count_admins(&self) -> Result<i64, AppError> {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE role = 'admin'")
            .fetch_one(&self.pool)
            .await
            .map_err(AppError::internal)
    }

    async fn list_users(&self, limit: i64, offset: i64) -> Result<Vec<User>, AppError> {
        let rows: Vec<UserRow> =
            sqlx::query_as("SELECT * FROM users ORDER BY created_at DESC LIMIT $1 OFFSET $2")
                .bind(limit)
                .bind(offset)
                .fetch_all(&self.pool)
                .await
                .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn update_user_role(&self, id: UserId, role: Role) -> Result<User, AppError> {
        let row: Option<UserRow> =
            sqlx::query_as("UPDATE users SET role = $2 WHERE id = $1 RETURNING *")
                .bind(id.as_uuid())
                .bind(role.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(AppError::internal)?;
        row.map(User::try_from)
            .transpose()?
            .ok_or_else(|| AppError::NotFound("người dùng".into()))
    }

    async fn set_user_ban(
        &self,
        id: UserId,
        banned_until: Option<DateTime<Utc>>,
    ) -> Result<User, AppError> {
        let row: Option<UserRow> =
            sqlx::query_as("UPDATE users SET banned_until = $2 WHERE id = $1 RETURNING *")
                .bind(id.as_uuid())
                .bind(banned_until)
                .fetch_optional(&self.pool)
                .await
                .map_err(AppError::internal)?;
        row.map(User::try_from)
            .transpose()?
            .ok_or_else(|| AppError::NotFound("người dùng".into()))
    }

    // --- refresh tokens ---
    async fn store_refresh_token(
        &self,
        user_id: UserId,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO refresh_tokens (token_hash, user_id, expires_at) VALUES ($1, $2, $3)",
        )
        .bind(token_hash)
        .bind(user_id.as_uuid())
        .bind(expires_at)
        .execute(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(())
    }

    async fn find_refresh_token_user(&self, token_hash: &str) -> Result<Option<User>, AppError> {
        let row: Option<UserRow> = sqlx::query_as(
            "SELECT u.* FROM users u
             JOIN refresh_tokens rt ON rt.user_id = u.id
             WHERE rt.token_hash = $1 AND rt.expires_at > now()",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(AppError::internal)?;
        row.map(User::try_from).transpose()
    }

    async fn revoke_refresh_token(&self, token_hash: &str) -> Result<(), AppError> {
        sqlx::query("DELETE FROM refresh_tokens WHERE token_hash = $1")
            .bind(token_hash)
            .execute(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(())
    }

    async fn revoke_all_refresh_tokens(&self, user_id: UserId) -> Result<(), AppError> {
        sqlx::query("DELETE FROM refresh_tokens WHERE user_id = $1")
            .bind(user_id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(())
    }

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
    ) -> Result<Story, AppError> {
        let mut tx = self.pool.begin().await.map_err(AppError::internal)?;
        let row: StoryRow = sqlx::query_as(&format!(
            "INSERT INTO stories (id, author_id, kind, title, synopsis, cover_url, status)
             VALUES ($1, $2, $3, $4, $5, $6, 'draft') RETURNING {STORY_COLS}"
        ))
        .bind(Uuid::new_v4())
        .bind(author_id.as_uuid())
        .bind(kind.as_str())
        .bind(title)
        .bind(synopsis)
        .bind(cover_url)
        .fetch_one(&mut *tx)
        .await
        .map_err(AppError::internal)?;
        let story_id = row.id;
        sqlx::query(
            "INSERT INTO story_genres (story_id, genre_id, is_primary) VALUES ($1, $2, true)",
        )
        .bind(story_id)
        .bind(primary_genre_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
        for gid in secondary_genre_ids.iter().take(2) {
            sqlx::query(
                "INSERT INTO story_genres (story_id, genre_id, is_primary)
                 VALUES ($1, $2, false) ON CONFLICT DO NOTHING",
            )
            .bind(story_id)
            .bind(gid.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        }
        tx.commit().await.map_err(AppError::internal)?;
        row.try_into()
    }

    async fn find_story(&self, id: StoryId) -> Result<Option<Story>, AppError> {
        let row: Option<StoryRow> =
            sqlx::query_as(&format!("SELECT {STORY_COLS} FROM stories WHERE id = $1"))
                .bind(id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(AppError::internal)?;
        row.map(Story::try_from).transpose()
    }

    async fn update_story(
        &self,
        id: StoryId,
        title: Option<&str>,
        synopsis: Option<&str>,
        cover_url: Option<&str>,
    ) -> Result<Story, AppError> {
        let row: Option<StoryRow> = sqlx::query_as(&format!(
            "UPDATE stories SET
                title = COALESCE($2, title),
                synopsis = COALESCE($3, synopsis),
                cover_url = COALESCE($4, cover_url),
                updated_at = now()
             WHERE id = $1 RETURNING {STORY_COLS}"
        ))
        .bind(id.as_uuid())
        .bind(title)
        .bind(synopsis)
        .bind(cover_url)
        .fetch_optional(&self.pool)
        .await
        .map_err(AppError::internal)?;
        row.map(Story::try_from)
            .transpose()?
            .ok_or_else(|| AppError::NotFound("truyện".into()))
    }

    async fn set_story_status(&self, id: StoryId, status: StoryStatus) -> Result<Story, AppError> {
        let published: Option<DateTime<Utc>> = if status == StoryStatus::Approved {
            Some(Utc::now())
        } else {
            None
        };
        let row: Option<StoryRow> = sqlx::query_as(&format!(
            "UPDATE stories SET status = $2,
                published_at = COALESCE($3, published_at),
                updated_at = now()
             WHERE id = $1 RETURNING {STORY_COLS}"
        ))
        .bind(id.as_uuid())
        .bind(status.as_str())
        .bind(published)
        .fetch_optional(&self.pool)
        .await
        .map_err(AppError::internal)?;
        row.map(Story::try_from)
            .transpose()?
            .ok_or_else(|| AppError::NotFound("truyện".into()))
    }

    async fn list_approved_stories(
        &self,
        q: Option<&str>,
        kind: Option<StoryKind>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Story>, AppError> {
        let kind_str = kind.map(|k| k.as_str().to_string());
        let rows: Vec<StoryRow> = sqlx::query_as(&format!(
            "SELECT {STORY_COLS} FROM stories
             WHERE status = 'approved'
               AND ($1::text IS NULL OR title ILIKE '%' || $1 || '%' OR synopsis ILIKE '%' || $1 || '%')
               AND ($2::text IS NULL OR kind = $2)
             ORDER BY published_at DESC NULLS LAST, created_at DESC
             LIMIT $3 OFFSET $4"
        ))
        .bind(q)
        .bind(kind_str)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn list_stories_by_author(&self, author_id: UserId) -> Result<Vec<Story>, AppError> {
        let rows: Vec<StoryRow> = sqlx::query_as(&format!(
            "SELECT {STORY_COLS} FROM stories WHERE author_id = $1 ORDER BY created_at DESC"
        ))
        .bind(author_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn list_stories_by_status(&self, status: StoryStatus) -> Result<Vec<Story>, AppError> {
        let rows: Vec<StoryRow> = sqlx::query_as(&format!(
            "SELECT {STORY_COLS} FROM stories WHERE status = $1 ORDER BY created_at ASC"
        ))
        .bind(status.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn stories_by_genre(
        &self,
        genre_id: GenreId,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Story>, AppError> {
        let rows: Vec<StoryRow> = sqlx::query_as(&format!(
            "SELECT {STORY_COLS} FROM stories s
             JOIN story_genres sg ON sg.story_id = s.id
             WHERE sg.genre_id = $1 AND s.status = 'approved'
             ORDER BY s.view_count DESC LIMIT $2 OFFSET $3"
        ))
        .bind(genre_id.as_uuid())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn increment_story_views(&self, id: StoryId) -> Result<(), AppError> {
        sqlx::query("UPDATE stories SET view_count = view_count + 1 WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(())
    }

    // --- chapters & paragraphs ---
    async fn create_chapter(
        &self,
        story_id: StoryId,
        number: i32,
        title: &str,
        paragraphs: &[String],
    ) -> Result<Chapter, AppError> {
        let mut tx = self.pool.begin().await.map_err(AppError::internal)?;
        let chapter_id = Uuid::new_v4();
        let row: ChapterRow = sqlx::query_as(
            "INSERT INTO chapters (id, story_id, number, title)
             VALUES ($1, $2, $3, $4)
             RETURNING id, story_id, number, title, view_count, created_at",
        )
        .bind(chapter_id)
        .bind(story_id.as_uuid())
        .bind(number)
        .bind(title)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| {
            if is_unique_violation(&e) {
                AppError::Conflict("số chương đã tồn tại".into())
            } else {
                AppError::internal(e)
            }
        })?;
        for (i, content) in paragraphs.iter().enumerate() {
            sqlx::query(
                "INSERT INTO paragraphs (id, chapter_id, position, content)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(Uuid::new_v4())
            .bind(chapter_id)
            .bind(i as i32)
            .bind(content)
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        }
        tx.commit().await.map_err(AppError::internal)?;
        Ok(row.into())
    }

    async fn list_chapters(&self, story_id: StoryId) -> Result<Vec<Chapter>, AppError> {
        let rows: Vec<ChapterRow> = sqlx::query_as(
            "SELECT id, story_id, number, title, view_count, created_at
             FROM chapters WHERE story_id = $1 ORDER BY number ASC",
        )
        .bind(story_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(rows.into_iter().map(Chapter::from).collect())
    }

    async fn find_chapter(&self, id: ChapterId) -> Result<Option<Chapter>, AppError> {
        let row: Option<ChapterRow> = sqlx::query_as(
            "SELECT id, story_id, number, title, view_count, created_at
             FROM chapters WHERE id = $1",
        )
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(row.map(Chapter::from))
    }

    async fn chapter_paragraphs(&self, chapter_id: ChapterId) -> Result<Vec<Paragraph>, AppError> {
        let rows: Vec<ParagraphRow> = sqlx::query_as(
            "SELECT id, chapter_id, position, content FROM paragraphs
             WHERE chapter_id = $1 ORDER BY position ASC",
        )
        .bind(chapter_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(rows.into_iter().map(Paragraph::from).collect())
    }

    async fn increment_chapter_views(&self, id: ChapterId) -> Result<(), AppError> {
        sqlx::query("UPDATE chapters SET view_count = view_count + 1 WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(())
    }

    async fn record_view(
        &self,
        story_id: StoryId,
        chapter_id: Option<ChapterId>,
        ip_hash: &str,
    ) -> Result<bool, AppError> {
        let res = sqlx::query(
            "INSERT INTO views (story_id, chapter_id, ip_hash, viewed_on)
             VALUES ($1, $2, $3, CURRENT_DATE) ON CONFLICT DO NOTHING",
        )
        .bind(story_id.as_uuid())
        .bind(chapter_id.map(|c| c.as_uuid()))
        .bind(ip_hash)
        .execute(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(res.rows_affected() == 1)
    }

    // --- genres & tags ---
    async fn list_genres(&self) -> Result<Vec<Genre>, AppError> {
        let rows: Vec<GenreRow> =
            sqlx::query_as("SELECT * FROM genres ORDER BY sort_order ASC, name ASC")
                .fetch_all(&self.pool)
                .await
                .map_err(AppError::internal)?;
        Ok(rows.into_iter().map(Genre::from).collect())
    }

    async fn find_genre_by_slug(&self, slug: &str) -> Result<Option<Genre>, AppError> {
        let row: Option<GenreRow> = sqlx::query_as("SELECT * FROM genres WHERE slug = $1")
            .bind(slug)
            .fetch_optional(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(row.map(Genre::from))
    }


    async fn story_genres(&self, story_id: StoryId) -> Result<Vec<(Genre, bool)>, AppError> {
        let rows: Vec<(Uuid, String, String, Option<Uuid>, Option<String>, i32, bool)> =
            sqlx::query_as(
                "SELECT g.id, g.name, g.slug, g.parent_id, g.description, g.sort_order, sg.is_primary
                 FROM genres g
                 JOIN story_genres sg ON sg.genre_id = g.id
                 WHERE sg.story_id = $1 ORDER BY sg.is_primary DESC",
            )
            .bind(story_id.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(rows
            .into_iter()
            .map(|(id, name, slug, parent_id, description, sort_order, is_primary)| {
                (
                    Genre {
                        id: GenreId(id),
                        name,
                        slug,
                        parent_id: parent_id.map(GenreId),
                        description,
                        sort_order,
                    },
                    is_primary,
                )
            })
            .collect())
    }

    async fn genre_story_counts(&self) -> Result<HashMap<GenreId, i64>, AppError> {
        let rows: Vec<GenreCountRow> = sqlx::query_as(
            "SELECT sg.genre_id, COUNT(*) AS c FROM story_genres sg
             JOIN stories s ON s.id = sg.story_id
             WHERE s.status = 'approved' GROUP BY sg.genre_id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(rows.into_iter().map(|r| (GenreId(r.genre_id), r.c)).collect())
    }

    async fn popular_tags(&self, limit: i64) -> Result<Vec<Tag>, AppError> {
        let rows: Vec<TagRow> = sqlx::query_as(
            "SELECT * FROM tags WHERE status = 'active' ORDER BY usage_count DESC, name ASC LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn find_tag_by_name(&self, name: &str) -> Result<Option<Tag>, AppError> {
        let row: Option<TagRow> = sqlx::query_as("SELECT * FROM tags WHERE name = $1")
            .bind(name)
            .fetch_optional(&self.pool)
            .await
            .map_err(AppError::internal)?;
        row.map(Tag::try_from).transpose()
    }

    async fn create_tag(&self, name: &str, slug: &str) -> Result<Tag, AppError> {
        let row: TagRow =
            sqlx::query_as("INSERT INTO tags (id, name, slug) VALUES ($1, $2, $3) RETURNING *")
                .bind(Uuid::new_v4())
                .bind(name)
                .bind(slug)
                .fetch_one(&self.pool)
                .await
                .map_err(|e| {
                    if is_unique_violation(&e) {
                        AppError::Conflict("nhãn đã tồn tại".into())
                    } else {
                        AppError::internal(e)
                    }
                })?;
        row.try_into()
    }

    async fn set_story_tags(&self, story_id: StoryId, tag_ids: &[TagId]) -> Result<Vec<Tag>, AppError> {
        let mut tx = self.pool.begin().await.map_err(AppError::internal)?;
        let old: Vec<Uuid> =
            sqlx::query_scalar("SELECT tag_id FROM story_tags WHERE story_id = $1")
                .bind(story_id.as_uuid())
                .fetch_all(&mut *tx)
                .await
                .map_err(AppError::internal)?;
        sqlx::query("DELETE FROM story_tags WHERE story_id = $1")
            .bind(story_id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        for tid in tag_ids {
            sqlx::query(
                "INSERT INTO story_tags (story_id, tag_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(story_id.as_uuid())
            .bind(tid.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        }
        // Recompute usage_count for every affected tag (old ∪ new).
        let mut affected: Vec<Uuid> = old;
        affected.extend(tag_ids.iter().map(|t| t.as_uuid()));
        affected.sort_unstable();
        affected.dedup();
        for tid in affected {
            sqlx::query(
                "UPDATE tags SET usage_count = (SELECT COUNT(*) FROM story_tags WHERE tag_id = $1)
                 WHERE id = $1",
            )
            .bind(tid)
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        }
        tx.commit().await.map_err(AppError::internal)?;
        self.story_tags(story_id).await
    }

    async fn remove_story_tag(&self, story_id: StoryId, tag_id: TagId) -> Result<(), AppError> {
        let mut tx = self.pool.begin().await.map_err(AppError::internal)?;
        sqlx::query("DELETE FROM story_tags WHERE story_id = $1 AND tag_id = $2")
            .bind(story_id.as_uuid())
            .bind(tag_id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(AppError::internal)?;
        sqlx::query(
            "UPDATE tags SET usage_count = (SELECT COUNT(*) FROM story_tags WHERE tag_id = $1)
             WHERE id = $1",
        )
        .bind(tag_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
        tx.commit().await.map_err(AppError::internal)?;
        Ok(())
    }

    async fn story_tags(&self, story_id: StoryId) -> Result<Vec<Tag>, AppError> {
        let rows: Vec<TagRow> = sqlx::query_as(
            "SELECT t.* FROM tags t JOIN story_tags st ON st.tag_id = t.id
             WHERE st.story_id = $1 AND t.status = 'active' ORDER BY t.name ASC",
        )
        .bind(story_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn bump_tag_usage(&self, tag_id: TagId, delta: i64) -> Result<(), AppError> {
        sqlx::query("UPDATE tags SET usage_count = usage_count + $2 WHERE id = $1")
            .bind(tag_id.as_uuid())
            .bind(delta as i32)
            .execute(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(())
    }

    // --- comments ---
    async fn create_comment(
        &self,
        user_id: UserId,
        story_id: StoryId,
        paragraph_id: Option<ParagraphId>,
        parent_id: Option<CommentId>,
        content: &str,
    ) -> Result<Comment, AppError> {
        let row: CommentRow = sqlx::query_as(
            "INSERT INTO comments (id, user_id, story_id, paragraph_id, parent_id, content, status)
             VALUES ($1, $2, $3, $4, $5, $6, 'visible') RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(user_id.as_uuid())
        .bind(story_id.as_uuid())
        .bind(paragraph_id.map(|p| p.as_uuid()))
        .bind(parent_id.map(|p| p.as_uuid()))
        .bind(content)
        .fetch_one(&self.pool)
        .await
        .map_err(AppError::internal)?;
        row.try_into()
    }

    async fn list_story_comments(
        &self,
        story_id: StoryId,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Comment>, AppError> {
        let rows: Vec<CommentRow> = sqlx::query_as(
            "SELECT * FROM comments
             WHERE story_id = $1 AND paragraph_id IS NULL AND status = 'visible'
             ORDER BY created_at DESC LIMIT $2 OFFSET $3",
        )
        .bind(story_id.as_uuid())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn list_paragraph_comments(
        &self,
        paragraph_id: ParagraphId,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Comment>, AppError> {
        let rows: Vec<CommentRow> = sqlx::query_as(
            "SELECT * FROM comments
             WHERE paragraph_id = $1 AND status = 'visible'
             ORDER BY created_at DESC LIMIT $2 OFFSET $3",
        )
        .bind(paragraph_id.as_uuid())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn find_comment(&self, id: CommentId) -> Result<Option<Comment>, AppError> {
        let row: Option<CommentRow> = sqlx::query_as("SELECT * FROM comments WHERE id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(AppError::internal)?;
        row.map(Comment::try_from).transpose()
    }

    async fn hide_comment(&self, id: CommentId) -> Result<(), AppError> {
        sqlx::query("UPDATE comments SET status = 'hidden' WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(AppError::internal)?;
        Ok(())
    }

    async fn count_story_comments(&self, story_id: StoryId) -> Result<i64, AppError> {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM comments WHERE story_id = $1 AND status = 'visible'",
        )
        .bind(story_id.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(AppError::internal)
    }

    // --- likes / ratings / favorites ---
    async fn like_story(&self, user_id: UserId, story_id: StoryId) -> Result<(), AppError> {
        let res = sqlx::query(
            "INSERT INTO likes (user_id, story_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(user_id.as_uuid())
        .bind(story_id.as_uuid())
        .execute(&self.pool)
        .await
        .map_err(AppError::internal)?;
        if res.rows_affected() == 0 {
            return Err(AppError::Conflict("bạn đã thích truyện này rồi".into()));
        }
        Ok(())
    }

    async fn count_story_likes(&self, story_id: StoryId) -> Result<i64, AppError> {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM likes WHERE story_id = $1")
            .bind(story_id.as_uuid())
            .fetch_one(&self.pool)
            .await
            .map_err(AppError::internal)
    }

    async fn rate_story(&self, user_id: UserId, story_id: StoryId, stars: i16) -> Result<(), AppError> {
        let mut tx = self.pool.begin().await.map_err(AppError::internal)?;
        sqlx::query(
            "INSERT INTO ratings (user_id, story_id, stars, updated_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (user_id, story_id)
             DO UPDATE SET stars = EXCLUDED.stars, updated_at = now()",
        )
        .bind(user_id.as_uuid())
        .bind(story_id.as_uuid())
        .bind(stars)
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
        sqlx::query(
            "UPDATE stories SET
                rating_count = (SELECT COUNT(*) FROM ratings WHERE story_id = $1),
                rating_avg = (SELECT COALESCE(AVG(stars), 0) FROM ratings WHERE story_id = $1)
             WHERE id = $1",
        )
        .bind(story_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(AppError::internal)?;
        tx.commit().await.map_err(AppError::internal)?;
        Ok(())
    }

    async fn rating_stats(&self, story_id: StoryId) -> Result<RatingStats, AppError> {
        let row: Option<(f64, i64)> = sqlx::query_as(
            "SELECT COALESCE(AVG(stars), 0)::float8, COUNT(*) FROM ratings WHERE story_id = $1",
        )
        .bind(story_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(AppError::internal)?;
        let (avg, count) = row.unwrap_or((0.0, 0));
        Ok(RatingStats { avg, count })
    }

    async fn add_favorite(
        &self,
        user_id: UserId,
        story_id: StoryId,
        collection: &str,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO favorites (user_id, story_id, collection)
             VALUES ($1, $2, $3)
             ON CONFLICT (user_id, story_id) DO UPDATE SET collection = EXCLUDED.collection",
        )
        .bind(user_id.as_uuid())
        .bind(story_id.as_uuid())
        .bind(collection)
        .execute(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(())
    }

    // --- rankings ---
    async fn top_by_views(&self, limit: i64) -> Result<Vec<Story>, AppError> {
        let rows: Vec<StoryRow> = sqlx::query_as(&format!(
            "SELECT {STORY_COLS} FROM stories
             WHERE status = 'approved' ORDER BY view_count DESC, created_at DESC LIMIT $1"
        ))
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn top_by_rating(&self, limit: i64, min_ratings: i64) -> Result<Vec<Story>, AppError> {
        let rows: Vec<StoryRow> = sqlx::query_as(&format!(
            "SELECT {STORY_COLS} FROM stories
             WHERE status = 'approved' AND rating_count >= $2
             ORDER BY rating_avg DESC, rating_count DESC LIMIT $1"
        ))
        .bind(limit)
        .bind(min_ratings as i32)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    // --- studio ---
    async fn views_by_day(&self, author_id: UserId, days: i64) -> Result<Vec<(String, i64)>, AppError> {
        let rows: Vec<DayCountRow> = sqlx::query_as(
            "SELECT to_char(v.viewed_on, 'YYYY-MM-DD') AS day, COUNT(*) AS c
             FROM views v
             JOIN chapters c2 ON c2.id = v.chapter_id
             JOIN stories s ON s.id = c2.story_id
             WHERE s.author_id = $1 AND v.viewed_on >= CURRENT_DATE - $2::int
             GROUP BY 1 ORDER BY 1 ASC",
        )
        .bind(author_id.as_uuid())
        .bind(days as i32)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(rows.into_iter().map(|r| (r.day, r.c)).collect())
    }

    // --- reports & moderation ---
    async fn list_reports(
        &self,
        status: Option<ReportStatus>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Report>, AppError> {
        let status_str = status.map(|s| s.as_str().to_string());
        let rows: Vec<ReportRow> = sqlx::query_as(
            "SELECT * FROM reports
             WHERE ($1::text IS NULL OR status = $1)
             ORDER BY created_at ASC LIMIT $2 OFFSET $3",
        )
        .bind(status_str)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(AppError::internal)?;
        rows_to(rows)
    }

    async fn find_report(&self, id: ReportId) -> Result<Option<Report>, AppError> {
        let row: Option<ReportRow> = sqlx::query_as("SELECT * FROM reports WHERE id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(AppError::internal)?;
        row.map(Report::try_from).transpose()
    }

    async fn resolve_report(&self, id: ReportId, status: ReportStatus) -> Result<Report, AppError> {
        let row: Option<ReportRow> =
            sqlx::query_as("UPDATE reports SET status = $2 WHERE id = $1 RETURNING *")
                .bind(id.as_uuid())
                .bind(status.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(AppError::internal)?;
        row.map(Report::try_from)
            .transpose()?
            .ok_or_else(|| AppError::NotFound("báo cáo".into()))
    }

    // --- audit ---
    async fn insert_audit_log(
        &self,
        actor_id: UserId,
        action: &str,
        metadata: serde_json::Value,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO audit_logs (id, actor_id, action, metadata) VALUES ($1, $2, $3, $4)",
        )
        .bind(Uuid::new_v4())
        .bind(actor_id.as_uuid())
        .bind(action)
        .bind(metadata)
        .execute(&self.pool)
        .await
        .map_err(AppError::internal)?;
        Ok(())
    }
}

/// True when the DB error is a unique-constraint violation (Postgres 23505).
fn is_unique_violation(e: &sqlx::Error) -> bool {
    if let sqlx::Error::Database(db_err) = e {
        return db_err.code().as_deref() == Some("23505");
    }
    false
}
