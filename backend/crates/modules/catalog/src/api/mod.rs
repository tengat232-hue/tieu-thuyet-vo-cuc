//! Catalog read facades (INTEGRATION section 5.2).

use std::collections::BTreeMap;

use kernel::{AppError, BlockDocument, ChapterId, StoryId, Timestamp, UserId};
use platform::ModuleDef;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "catalog.story_progress", rename_all = "snake_case")]
pub enum StoryProgress {
    Ongoing,
    Completed,
    Hiatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorRef {
    pub user_id: UserId,
    pub pen_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterListItem {
    pub number: u32,
    pub title: String,
    pub published_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicStory {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub author: AuthorRef,
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub word_count: u64,
    pub last_chapter_at: Timestamp,
    pub chapters: Vec<ChapterListItem>,
}

/// One row of [`newest_stories`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedStory {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub author: AuthorRef,
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub last_chapter_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicChapter {
    pub id: ChapterId,
    pub story_id: StoryId,
    pub story_slug: String,
    pub story_title: String,
    pub number: u32,
    pub title: String,
    pub published_at: Timestamp,
    pub word_count: u32,
    pub content: BlockDocument,
    pub prev: Option<u32>,
    pub next: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryRef {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub author_id: UserId,
    pub visible: bool,
}

/// One bookshelf card (LB-01 `story_cards`): what the library shows for a
/// story without reading catalog tables itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryCard {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub author: AuthorRef,
    pub published_chapter_count: u32,
    pub visible: bool,
}

/// Cards for these ids, one query. Hidden stories come back with
/// `visible: false` so a shelf can say "không còn khả dụng" (LB-01).
pub async fn story_cards(
    conn: &mut PgConnection,
    ids: &[StoryId],
) -> Result<Vec<StoryCard>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        slug: String,
        title: String,
        author_id: Uuid,
        pen_name: String,
        published_chapter_count: i32,
        visible: bool,
    }
    check_ids(ids.len())?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(
        "select s.id, s.slug::text as slug, s.title, s.author_id,          a.pen_name::text as pen_name, s.published_chapter_count,          (s.review_state = 'approved' and s.published_chapter_count > 0           and s.deleted_at is null) as visible          from catalog.stories s          join catalog.author_profiles a on a.user_id = s.author_id          where s.id = any($1)",
    )
    .bind(&uuids)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|r| StoryCard {
            id: StoryId::from_uuid(r.id),
            slug: r.slug,
            title: r.title,
            author: AuthorRef {
                user_id: UserId::from_uuid(r.author_id),
                pen_name: r.pen_name,
            },
            published_chapter_count: u32::try_from(r.published_chapter_count).unwrap_or(0),
            visible: r.visible,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterRef {
    pub id: ChapterId,
    pub story_id: StoryId,
    pub number: Option<u32>,
    pub visible: bool,
}

#[derive(sqlx::FromRow)]
struct StoryRefRow {
    id: Uuid,
    slug: String,
    title: String,
    author_id: Uuid,
    visible: bool,
}
#[derive(sqlx::FromRow)]
struct ChapterRefRow {
    id: Uuid,
    story_id: Uuid,
    number: Option<i32>,
    visible: bool,
}

#[derive(sqlx::FromRow)]
struct PublishStoryRow {
    author_id: Uuid,
    visible: bool,
}

const VISIBLE_STORY: &str =
    "s.review_state = 'approved' and s.published_chapter_count > 0 and s.deleted_at is null";

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn ts(dt: OffsetDateTime) -> Timestamp {
    Timestamp::from_offset(dt)
}

pub async fn public_story_by_slug(
    conn: &mut PgConnection,
    slug: &str,
) -> Result<Option<PublicStory>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        slug: String,
        title: String,
        synopsis: String,
        author_id: Uuid,
        pen_name: String,
        progress: StoryProgress,
        published_chapter_count: i32,
        word_count: i64,
        last_chapter_at: Option<OffsetDateTime>,
        chapters: serde_json::Value,
    }
    let row: Option<Row> = sqlx::query_as(&format!(
        "select s.id, s.slug::text as slug, s.title, s.synopsis, s.author_id, \
         a.pen_name::text as pen_name, s.progress, s.published_chapter_count, \
         s.word_count, s.last_chapter_at, \
         coalesce((select jsonb_agg(jsonb_build_object('number', c.number, 'title', c.title, \
           'published_at', c.published_at) order by c.number) \
           from (select number, title, published_at from catalog.chapters \
                 where story_id = s.id and state = 'published' order by number limit 200) c), \
           '[]'::jsonb) as chapters \
         from catalog.stories s join catalog.author_profiles a on a.user_id = s.author_id \
         where s.slug = $1::citext and {VISIBLE_STORY}"
    ))
    .bind(slug)
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    let Some(row) = row else { return Ok(None) };
    let chapters = row
        .chapters
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(ChapterListItem {
                        number: u32::try_from(item.get("number")?.as_i64()?).ok()?,
                        title: item.get("title")?.as_str()?.to_owned(),
                        published_at: ts(OffsetDateTime::parse(
                            item.get("published_at")?.as_str()?,
                            &time::format_description::well_known::Rfc3339,
                        )
                        .ok()?),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(PublicStory {
        id: StoryId::from_uuid(row.id),
        slug: row.slug,
        title: row.title,
        synopsis: row.synopsis,
        author: AuthorRef {
            user_id: UserId::from_uuid(row.author_id),
            pen_name: row.pen_name,
        },
        progress: row.progress,
        published_chapter_count: u32::try_from(row.published_chapter_count).unwrap_or(0),
        word_count: u64::try_from(row.word_count).unwrap_or(0),
        last_chapter_at: row.last_chapter_at.map_or_else(Timestamp::now, ts),
        chapters,
    }))
}

/// The public stories updated last, newest first; equal times by id, descending (M0-35).
///
/// The inner query stops after `limit` rows of `stories_visible_recent_idx`, before the join.
/// That index puts null first, hence `is not null`.
pub async fn newest_stories(
    conn: &mut PgConnection,
    limit: u32,
) -> Result<Vec<ListedStory>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        slug: String,
        title: String,
        author_id: Uuid,
        pen_name: String,
        progress: StoryProgress,
        published_chapter_count: i32,
        last_chapter_at: OffsetDateTime,
    }
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "select n.id, n.slug, n.title, n.author_id, a.pen_name::text as pen_name, \
         n.progress, n.published_chapter_count, n.last_chapter_at \
         from (select s.id, s.slug::text as slug, s.title, s.author_id, s.progress, \
                 s.published_chapter_count, s.last_chapter_at \
               from catalog.stories s \
               where {VISIBLE_STORY} and s.last_chapter_at is not null \
               order by s.last_chapter_at desc, s.id desc limit $1) n \
         join catalog.author_profiles a on a.user_id = n.author_id \
         order by n.last_chapter_at desc, n.id desc"
    ))
    .bind(i64::from(limit))
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|r| ListedStory {
            id: StoryId::from_uuid(r.id),
            slug: r.slug,
            title: r.title,
            author: AuthorRef {
                user_id: UserId::from_uuid(r.author_id),
                pen_name: r.pen_name,
            },
            progress: r.progress,
            published_chapter_count: u32::try_from(r.published_chapter_count).unwrap_or(0),
            last_chapter_at: ts(r.last_chapter_at),
        })
        .collect())
}

pub async fn public_chapter(
    conn: &mut PgConnection,
    story: StoryId,
    number: u32,
) -> Result<Option<PublicChapter>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        story_id: Uuid,
        story_slug: String,
        story_title: String,
        number: i32,
        title: String,
        published_at: Option<OffsetDateTime>,
        word_count: i32,
        content: serde_json::Value,
        prev: Option<i32>,
        next: Option<i32>,
    }
    let row: Option<Row> = sqlx::query_as(&format!(
        "select c.id, c.story_id, s.slug::text as story_slug, s.title as story_title, \
         c.number, c.title, c.published_at, c.word_count, r.content, \
         (select max(number) from catalog.chapters where story_id = c.story_id \
            and state = 'published' and number < c.number) as prev, \
         (select min(number) from catalog.chapters where story_id = c.story_id \
            and state = 'published' and number > c.number) as next \
         from catalog.chapters c \
         join catalog.stories s on s.id = c.story_id \
         join catalog.chapter_revisions r on r.id = c.current_revision_id \
         where c.story_id = $1 and c.number = $2 and c.state = 'published' and {VISIBLE_STORY}"
    ))
    .bind(story.as_uuid())
    .bind(i32::try_from(number).unwrap_or(i32::MAX))
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    let Some(row) = row else { return Ok(None) };
    let content: BlockDocument = serde_json::from_value(row.content)
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    Ok(Some(PublicChapter {
        id: ChapterId::from_uuid(row.id),
        story_id: StoryId::from_uuid(row.story_id),
        story_slug: row.story_slug,
        story_title: row.story_title,
        number: u32::try_from(row.number).unwrap_or(0),
        title: row.title,
        published_at: row.published_at.map_or_else(Timestamp::now, ts),
        word_count: u32::try_from(row.word_count).unwrap_or(0),
        content,
        prev: row.prev.and_then(|n| u32::try_from(n).ok()),
        next: row.next.and_then(|n| u32::try_from(n).ok()),
    }))
}

fn check_ids(len: usize) -> Result<(), AppError> {
    if len > 500 {
        let mut fields = BTreeMap::new();
        fields.insert("ids".to_owned(), "at most 500 ids");
        return Err(AppError::invalid("catalog.too_many_ids", fields));
    }
    Ok(())
}

pub async fn story_refs(
    conn: &mut PgConnection,
    ids: &[StoryId],
) -> Result<Vec<StoryRef>, AppError> {
    check_ids(ids.len())?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<StoryRefRow> = sqlx::query_as(
        "select s.id, s.slug::text as slug, s.title, s.author_id, \
         (s.review_state = 'approved' and s.published_chapter_count > 0 \
          and s.deleted_at is null) as visible \
         from catalog.stories s where s.id = any($1)",
    )
    .bind(&uuids)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|r| StoryRef {
            id: StoryId::from_uuid(r.id),
            slug: r.slug,
            title: r.title,
            author_id: UserId::from_uuid(r.author_id),
            visible: r.visible,
        })
        .collect())
}

pub async fn chapter_refs(
    conn: &mut PgConnection,
    ids: &[ChapterId],
) -> Result<Vec<ChapterRef>, AppError> {
    check_ids(ids.len())?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(ChapterId::as_uuid).collect();
    let rows: Vec<ChapterRefRow> = sqlx::query_as(
        "select c.id, c.story_id, c.number, \
         (c.state = 'published' and s.review_state = 'approved' \
          and s.published_chapter_count > 0 and s.deleted_at is null) as visible \
         from catalog.chapters c join catalog.stories s on s.id = c.story_id \
         where c.id = any($1)",
    )
    .bind(&uuids)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|r| ChapterRef {
            id: ChapterId::from_uuid(r.id),
            story_id: StoryId::from_uuid(r.story_id),
            number: r.number.and_then(|n| u32::try_from(n).ok()),
            visible: r.visible,
        })
        .collect())
}

#[must_use]
pub fn public_paths(slug: &str, chapter: Option<u32>) -> Vec<String> {
    let mut paths = vec![format!("/truyen/{slug}")];
    if let Some(n) = chapter {
        paths.push(format!("/truyen/{slug}/chuong-{n}"));
    }
    paths
}

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[];

#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: crate::http::routes,
        openapi: crate::http::openapi,
        jobs: crate::jobs::JOBS,
        subscriptions: crate::jobs::SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[
            "catalog.story_not_found",
            "catalog.chapter_not_found",
            "catalog.bad_slug",
            "catalog.bad_chapter_number",
            "catalog.invalid_story",
            "catalog.slug_taken",
        ],
        background: &[],
    }
}

pub use crate::app::add_story::{AddedStory, NewStory, add_story};
pub use crate::app::seed::{SeedManifestEntry, SeedOptions, SeedReport, seed_test_data};
pub mod events {
    use kernel::{ChapterId, Event, StoryId, UserId};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ChapterPublishedV1 {
        pub story_id: StoryId,
        pub chapter_id: ChapterId,
        pub number: u32,
        pub author_id: UserId,
    }

    impl Event for ChapterPublishedV1 {
        const KIND: &'static str = "catalog.chapter_published.v1";
    }
}

/// Publish a new chapter in the caller's transaction (M0-10).
pub async fn publish_new_chapter(
    conn: &mut PgConnection,
    ctx: &kernel::Ctx,
    registry: &platform::Registry,
    story: StoryId,
    title: &str,
    content: BlockDocument,
) -> Result<ChapterRef, AppError> {
    Ok(
        publish_new_chapter_with_event(conn, ctx, registry, story, title, content)
            .await?
            .0,
    )
}

/// Same as [`publish_new_chapter`], also returning the event id (CLI).
pub async fn publish_new_chapter_with_event(
    conn: &mut PgConnection,
    ctx: &kernel::Ctx,
    registry: &platform::Registry,
    story: StoryId,
    title: &str,
    content: BlockDocument,
) -> Result<(ChapterRef, Uuid), AppError> {
    content.validate()?;
    // Lock the story row: serializes numbering per story.
    let row: Option<PublishStoryRow> = sqlx::query_as(
        "select author_id, (review_state = 'approved' \
          and published_chapter_count > 0 and deleted_at is null) as visible \
         from catalog.stories where id = $1 for update",
    )
    .bind(story.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some(row) = row.filter(|r| r.visible) else {
        return Err(AppError::not_found("catalog.story_not_found"));
    };
    let author = UserId::from_uuid(row.author_id);
    append_chapter(conn, ctx, registry, story, author, title, &content).await
}

/// Number, store and announce one more chapter. The caller has validated the content, holds
/// the story row and knows that readers may see the story: nothing here checks that.
pub(crate) async fn append_chapter(
    conn: &mut PgConnection,
    ctx: &kernel::Ctx,
    registry: &platform::Registry,
    story: StoryId,
    author_id: UserId,
    title: &str,
    content: &BlockDocument,
) -> Result<(ChapterRef, Uuid), AppError> {
    let next: i32 = sqlx::query_scalar(
        "select coalesce(max(number), 0) + 1 from catalog.chapters where story_id = $1",
    )
    .bind(story.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let chapter_id = ChapterId::new();
    let revision_id = kernel::RevisionId::new();
    let words = content.word_count();
    let published_at = ctx.now.as_offset();
    sqlx::query(
        "insert into catalog.chapters \
         (id, story_id, number, title, state, published_at, current_revision_id, word_count) \
         values ($1, $2, $3, $4, 'published', $5, $6, $7)",
    )
    .bind(chapter_id.as_uuid())
    .bind(story.as_uuid())
    .bind(next)
    .bind(title)
    .bind(published_at)
    .bind(revision_id.as_uuid())
    .bind(i32::try_from(words).unwrap_or(i32::MAX))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "insert into catalog.chapter_revisions \
         (id, chapter_id, revision_no, content, word_count, created_by) \
         values ($1, $2, 1, $3, $4, $5)",
    )
    .bind(revision_id.as_uuid())
    .bind(chapter_id.as_uuid())
    .bind(serde_json::to_value(content).map_err(|e| AppError::internal(e.into()))?)
    .bind(i32::try_from(words).unwrap_or(i32::MAX))
    .bind(author_id.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "update catalog.stories set published_chapter_count = published_chapter_count + 1, \
         word_count = word_count + $2, last_chapter_at = $3, updated_at = $3 where id = $1",
    )
    .bind(story.as_uuid())
    .bind(i64::from(words))
    .bind(published_at)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let number = u32::try_from(next).unwrap_or(0);
    let event = events::ChapterPublishedV1 {
        story_id: story,
        chapter_id,
        number,
        author_id,
    };
    let event_id = platform::emit(conn, registry, &kernel::FixedClock::new(ctx.now), &event)
        .await
        .map_err(AppError::internal)?;
    Ok((
        ChapterRef {
            id: chapter_id,
            story_id: story,
            number: Some(number),
            visible: true,
        },
        event_id,
    ))
}

/// Lightweight visible-story lookup by slug (M0-09).
pub async fn story_id_by_slug(
    conn: &mut PgConnection,
    slug: &str,
) -> Result<Option<StoryId>, AppError> {
    let id: Option<Uuid> = sqlx::query_scalar(&format!(
        "select s.id from catalog.stories s where s.slug = $1::citext and {VISIBLE_STORY}"
    ))
    .bind(slug)
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    Ok(id.map(StoryId::from_uuid))
}
