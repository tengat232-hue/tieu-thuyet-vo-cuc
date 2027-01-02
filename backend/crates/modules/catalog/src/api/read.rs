//! Catalog read facades (INTEGRATION section 5.2), split by topic in CN-02.

use std::collections::BTreeMap;

use kernel::{
    AppError, BlockDocument, ChapterId, Cursor, MediaId, Page, PageRequest, ParagraphId, StoryId,
    Timestamp, UserId,
};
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
    // One title rule for `publish` and `add-story` (CN-02, #285).
    let title = crate::app::add_story::clean_title(title, 1..=150).map_err(|_| {
        let mut fields = BTreeMap::new();
        fields.insert(
            "title".to_owned(),
            "must have 1 to 150 characters and no control characters",
        );
        AppError::invalid("catalog.invalid_story", fields)
    })?;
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
    append_chapter(conn, ctx, registry, story, author, &title, &content).await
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
    let event = crate::api::events::ChapterPublishedV1 {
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

/// The cover of a card: three addresses and the dominant colour `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    pub s: String,
    pub m: String,
    pub l: String,
    pub color: String,
}

/// The author as a card shows them. `handle` is `None` for an author made
/// by `add-story`, who has no account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardAuthor {
    pub user_id: UserId,
    pub pen_name: String,
    pub handle: Option<String>,
}

/// One story as every list shows it (CN-02). Its JSON is exactly `Card`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryCard {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub author: CardAuthor,
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub last_chapter_at: Timestamp,
    pub cover: Option<Cover>,
    pub total_reads: i64,
    pub rating_avg: Option<f64>,
    pub rating_count: i64,
}

/// The cards of these stories, in the order asked (CN-02). Unknown and
/// invisible stories are left out; an id asked twice is answered twice.
///
/// One query of its own, one for the covers and one for the handles, for
/// 1 to 100 ids alike; a query that has nothing to ask for is left out.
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
        progress: StoryProgress,
        published_chapter_count: i32,
        last_chapter_at: OffsetDateTime,
        cover_media_id: Option<Uuid>,
        total_reads: i64,
        rating_count: i64,
        rating_avg: Option<f64>,
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "select s.id, s.slug::text as slug, s.title, s.author_id, \
         a.pen_name::text as pen_name, s.progress, s.published_chapter_count, \
         coalesce(s.last_chapter_at, s.first_published_at, s.created_at) as last_chapter_at, \
         s.cover_media_id, coalesce(c.total_reads, 0) as total_reads, \
         coalesce(c.rating_count, 0)::bigint as rating_count, \
         case when coalesce(c.rating_count, 0) > 0 \
              then c.rating_sum::float8 / c.rating_count end as rating_avg \
         from catalog.stories s \
         join catalog.author_profiles a on a.user_id = s.author_id \
         left join catalog.story_counters c on c.story_id = s.id \
         where s.id = any($1) and {VISIBLE_STORY}"
    ))
    .bind(&uuids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    // The covers, asked once for all of them.
    let mut wanted: Vec<MediaId> = Vec::new();
    for row in &rows {
        if let Some(picture) = row.cover_media_id.map(MediaId::from_uuid)
            && !wanted.contains(&picture)
        {
            wanted.push(picture);
        }
    }
    let mut covers: std::collections::HashMap<Uuid, Cover> = std::collections::HashMap::new();
    if !wanted.is_empty() {
        for sizes in media::api::variants(conn, &wanted).await? {
            if let (Some(s), Some(m), Some(l), Some(color)) =
                (sizes.s, sizes.m, sizes.l, sizes.dominant_color)
            {
                covers.insert(sizes.id.as_uuid(), Cover { s, m, l, color });
            }
        }
    }

    // The handles, asked once for all of them.
    let mut authors: Vec<UserId> = Vec::new();
    for row in &rows {
        let author = UserId::from_uuid(row.author_id);
        if !authors.contains(&author) {
            authors.push(author);
        }
    }
    let mut handles: std::collections::HashMap<Uuid, String> = std::collections::HashMap::new();
    for public in identity::api::users_public(conn, &authors).await? {
        handles.insert(public.id.as_uuid(), public.handle);
    }

    let by_id: std::collections::HashMap<Uuid, StoryCard> = rows
        .into_iter()
        .map(|row| {
            let card = StoryCard {
                id: StoryId::from_uuid(row.id),
                slug: row.slug,
                title: row.title,
                author: CardAuthor {
                    user_id: UserId::from_uuid(row.author_id),
                    pen_name: row.pen_name,
                    handle: handles.get(&row.author_id).cloned(),
                },
                progress: row.progress,
                published_chapter_count: u32::try_from(row.published_chapter_count).unwrap_or(0),
                last_chapter_at: ts(row.last_chapter_at),
                cover: row
                    .cover_media_id
                    .and_then(|picture| covers.get(&picture).cloned()),
                total_reads: row.total_reads,
                rating_avg: row.rating_avg,
                rating_count: row.rating_count,
            };
            (row.id, card)
        })
        .collect();
    Ok(ids
        .iter()
        .filter_map(|id| by_id.get(&id.as_uuid()).cloned())
        .collect())
}

/// Declared in CN-02; a later module builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn paragraph_exists(
    _conn: &mut PgConnection,
    _chapter: ChapterId,
    _paragraph: &ParagraphId,
) -> Result<bool, AppError> {
    std::future::ready(Err(platform::not_built("catalog.anchors"))).await
}

/// The refusal for a story that is unknown or not visible.
#[must_use]
pub fn story_not_found() -> AppError {
    AppError::not_found("catalog.story_not_found")
}

/// Every story of the author except deleted ones, sorted by id.
///
/// # Errors
/// A database error, or a cursor that is not ours.
pub async fn stories_of_author(
    conn: &mut PgConnection,
    author: UserId,
    page: PageRequest,
) -> Result<Page<StoryRef>, AppError> {
    let after: Option<StoryId> = page.cursor.as_ref().map(Cursor::decode).transpose()?;
    let rows: Vec<StoryRefRow> = sqlx::query_as(&format!(
        "select s.id, s.slug::text as slug, s.title, s.author_id, ({VISIBLE_STORY}) as visible \
         from catalog.stories s \
         where s.author_id = $1 and s.review_state <> 'deleted' and s.deleted_at is null \
           and ($2::uuid is null or s.id > $2) \
         order by s.id limit $3"
    ))
    .bind(author.as_uuid())
    .bind(after.map(|id| id.as_uuid()))
    .bind(i64::from(page.limit) + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let limit = usize::from(page.limit);
    let more = rows.len() > limit;
    let items: Vec<StoryRef> = rows
        .into_iter()
        .take(limit)
        .map(|r| StoryRef {
            id: StoryId::from_uuid(r.id),
            slug: r.slug,
            title: r.title,
            author_id: UserId::from_uuid(r.author_id),
            visible: r.visible,
        })
        .collect();
    let last = items.last().filter(|_| more);
    let next_cursor = last.map(|story| Cursor::encode(&story.id));
    Ok(Page { items, next_cursor })
}

/// Each visible story with how many chapters it published since `from`, sorted by id.
///
/// # Errors
/// A database error.
pub async fn published_since(
    conn: &mut PgConnection,
    from: Timestamp,
) -> Result<Vec<(StoryId, u32)>, AppError> {
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(&format!(
        "select s.id, count(*) \
         from catalog.chapters c join catalog.stories s on s.id = c.story_id \
         where c.state = 'published' and c.published_at >= $1 and {VISIBLE_STORY} \
         group by s.id order by s.id"
    ))
    .bind(from.as_offset())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(id, count)| (StoryId::from_uuid(id), u32::try_from(count).unwrap_or(0)))
        .collect())
}

/// A place in the list of published chapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChapterCursor {
    pub at: Timestamp,
    pub id: ChapterId,
}

/// One published chapter, for the control room. No text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedChapter {
    pub id: ChapterId,
    pub at: Timestamp,
    pub story: StoryId,
    pub number: u32,
    pub story_title: String,
    pub author: UserId,
}

/// The visible chapters up to `until` by `(at, id)`: without a cursor the newest ones, with a
/// cursor the first ones after it; the newest last.
///
/// # Errors
/// A database error.
pub async fn recent_chapters(
    conn: &mut PgConnection,
    after: Option<ChapterCursor>,
    until: Timestamp,
    limit: u32,
) -> Result<Vec<PublishedChapter>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        published_at: OffsetDateTime,
        story_id: Uuid,
        number: i32,
        title: String,
        author_id: Uuid,
    }
    let direction = if after.is_some() { "asc" } else { "desc" };
    let (at, id) = match after {
        Some(cursor) => (cursor.at.as_offset(), cursor.id.as_uuid()),
        None => (OffsetDateTime::UNIX_EPOCH, Uuid::nil()),
    };
    let mut rows: Vec<Row> = sqlx::query_as(&format!(
        "select c.id, c.published_at, c.story_id, c.number, s.title, s.author_id \
         from catalog.chapters c join catalog.stories s on s.id = c.story_id \
         where c.state = 'published' and c.number is not null and {VISIBLE_STORY} \
           and (c.published_at, c.id) > ($1, $2) and c.published_at <= $3 \
         order by c.published_at {direction}, c.id {direction} limit $4"
    ))
    .bind(at)
    .bind(id)
    .bind(until.as_offset())
    .bind(i64::from(limit))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    if after.is_none() {
        rows.reverse();
    }
    Ok(rows
        .into_iter()
        .map(|row| PublishedChapter {
            id: ChapterId::from_uuid(row.id),
            at: ts(row.published_at),
            story: StoryId::from_uuid(row.story_id),
            number: u32::try_from(row.number).unwrap_or(0),
            story_title: row.title,
            author: UserId::from_uuid(row.author_id),
        })
        .collect())
}

/// A chapter as its author sees it in the statistics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnChapter {
    pub id: ChapterId,
    pub number: u32,
    pub title: String,
}

/// The published and hidden chapters by number, whatever the state of the story.
///
/// # Errors
/// A database error.
pub async fn chapters_of_story(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<Vec<OwnChapter>, AppError> {
    let rows: Vec<(Uuid, i32, String)> = sqlx::query_as(
        "select id, number, title from catalog.chapters \
         where story_id = $1 and state in ('published', 'hidden') and number is not null \
         order by number",
    )
    .bind(story.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(id, number, title)| OwnChapter {
            id: ChapterId::from_uuid(id),
            number: u32::try_from(number).unwrap_or(0),
            title,
        })
        .collect())
}
