//! Reference for the proof of the CN-02 pack. Never merged.
#![allow(clippy::pedantic)]

use std::collections::HashMap;

use kernel::{AppError, MediaId, StoryId, Timestamp, UserId};
use serde::Serialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{StoryProgress, VISIBLE_STORY, db_err};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cover {
    pub s: String,
    pub m: String,
    pub l: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardAuthor {
    pub user_id: UserId,
    pub pen_name: String,
    pub handle: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryCard {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub author: CardAuthor,
    pub progress: StoryProgress,
    pub published_chapter_count: i32,
    pub last_chapter_at: Timestamp,
    pub cover: Option<Cover>,
    pub total_reads: i64,
    pub rating_avg: Option<f64>,
    pub rating_count: i32,
}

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
    rating_avg: Option<f64>,
    rating_count: i32,
}

pub async fn story_cards(
    conn: &mut PgConnection,
    ids: &[StoryId],
) -> Result<Vec<StoryCard>, AppError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "select s.id, s.slug::text as slug, s.title, s.author_id, a.pen_name::text as pen_name, \
         s.progress, s.published_chapter_count, \
         coalesce(s.last_chapter_at, s.created_at) as last_chapter_at, s.cover_media_id, \
         coalesce(k.total_reads, 0) as total_reads, coalesce(k.rating_count, 0) as rating_count, \
         k.rating_sum::float8 / nullif(k.rating_count, 0) as rating_avg \
         from catalog.stories s join catalog.author_profiles a on a.user_id = s.author_id \
         left join catalog.story_counters k on k.story_id = s.id \
         where s.id = any($1) and {VISIBLE_STORY}"
    ))
    .bind(&uuids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let unique = |list: Vec<Uuid>| {
        let mut list = list;
        list.sort_unstable();
        list.dedup();
        list
    };
    let picture_ids = unique(rows.iter().filter_map(|r| r.cover_media_id).collect());
    let picture_ids: Vec<MediaId> = picture_ids.into_iter().map(MediaId::from_uuid).collect();
    let mut covers = HashMap::new();
    if !picture_ids.is_empty() {
        for v in media::api::variants(conn, &picture_ids).await? {
            if let (Some(s), Some(m), Some(l), Some(color)) = (v.s, v.m, v.l, v.dominant_color) {
                covers.insert(v.id.as_uuid(), Cover { s, m, l, color });
            }
        }
    }
    let authors = unique(rows.iter().map(|r| r.author_id).collect());
    let authors: Vec<UserId> = authors.into_iter().map(UserId::from_uuid).collect();
    let mut handles = HashMap::new();
    if !authors.is_empty() {
        for user in identity::api::users_public(conn, &authors).await? {
            handles.insert(user.id.as_uuid(), user.handle);
        }
    }
    let cards: HashMap<Uuid, StoryCard> = rows
        .into_iter()
        .map(|r| {
            let card = StoryCard {
                id: StoryId::from_uuid(r.id),
                slug: r.slug,
                title: r.title,
                author: CardAuthor {
                    user_id: UserId::from_uuid(r.author_id),
                    pen_name: r.pen_name,
                    handle: handles.get(&r.author_id).cloned(),
                },
                progress: r.progress,
                published_chapter_count: r.published_chapter_count,
                last_chapter_at: Timestamp::from_offset(r.last_chapter_at),
                cover: r.cover_media_id.and_then(|id| covers.get(&id).cloned()),
                total_reads: r.total_reads,
                rating_avg: r.rating_avg,
                rating_count: r.rating_count,
            };
            (r.id, card)
        })
        .collect();
    Ok(uuids
        .iter()
        .filter_map(|id| cards.get(id).cloned())
        .collect())
}

/// Reference only: what CN-02 declares and a later module builds.
pub struct SuggestEntry;
pub struct HotInput;

#[allow(clippy::missing_errors_doc, clippy::unused_async)]
pub async fn paragraph_exists(
    _conn: &mut PgConnection,
    _chapter: kernel::ChapterId,
    _p: &kernel::ParagraphId,
) -> Result<bool, AppError> {
    Err(platform::not_built("catalog.anchors"))
}

#[allow(clippy::missing_errors_doc, clippy::unused_async)]
pub async fn published_since(
    _conn: &mut PgConnection,
    _from: kernel::Timestamp,
) -> Result<Vec<(StoryId, u32)>, AppError> {
    Err(platform::not_built("catalog.list"))
}

#[allow(clippy::missing_errors_doc, clippy::unused_async)]
pub async fn suggest_entries(
    _conn: &mut PgConnection,
    _after: Option<StoryId>,
    _limit: u32,
) -> Result<Vec<SuggestEntry>, AppError> {
    Err(platform::not_built("catalog.search"))
}

#[allow(clippy::missing_errors_doc, clippy::unused_async)]
pub async fn hot_inputs(_conn: &mut PgConnection) -> Result<Vec<HotInput>, AppError> {
    Err(platform::not_built("catalog.counters"))
}
