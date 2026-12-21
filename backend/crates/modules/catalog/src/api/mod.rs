//! Public facade for `catalog` (M0-26 verify stub, DO NOT MERGE).

use std::collections::BTreeMap;

use kernel::{AppError, BlockDocument, ChapterId, StoryId, Timestamp, UserId};
use platform::ModuleDef;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row};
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorRef {
    pub user_id: UserId,
    pub pen_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterListItem {
    pub number: u32,
    pub title: String,
    pub published_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryRef {
    pub id: StoryId,
    pub slug: String,
    pub title: String,
    pub author_id: UserId,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterRef {
    pub id: ChapterId,
    pub story_id: StoryId,
    pub number: Option<u32>,
    pub visible: bool,
}

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn too_many_ids() -> AppError {
    AppError::invalid(
        "catalog.too_many_ids",
        BTreeMap::from([("ids".to_owned(), "too_many")]),
    )
}

fn to_u32(v: i32) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

fn to_u64(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

pub async fn public_story_by_slug(
    conn: &mut PgConnection,
    slug: &str,
) -> Result<Option<PublicStory>, AppError> {
    let row = sqlx::query(
        "select s.id, s.slug::text as slug, s.title, s.synopsis, s.author_id, \
                a.pen_name::text as pen_name, s.progress, s.published_chapter_count, \
                s.word_count, s.last_chapter_at \
         from catalog.stories s \
         join catalog.author_profiles a on a.user_id = s.author_id \
         where s.slug = $1::text::citext \
           and s.review_state = 'approved' \
           and s.published_chapter_count > 0 \
           and s.deleted_at is null",
    )
    .bind(slug)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;

    let Some(r) = row else {
        return Ok(None);
    };
    let story_id: StoryId = r.try_get("id").map_err(db_err)?;
    let last_dt: OffsetDateTime = r.try_get("last_chapter_at").map_err(db_err)?;

    let chapter_rows = sqlx::query(
        "select number, title, published_at \
         from catalog.chapters \
         where story_id = $1 and state = 'published' \
         order by number asc \
         limit 200",
    )
    .bind(story_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;

    let chapters = chapter_rows
        .into_iter()
        .map(|cr| {
            let num: i32 = cr.try_get("number").map_err(db_err)?;
            let pub_dt: OffsetDateTime = cr.try_get("published_at").map_err(db_err)?;
            Ok(ChapterListItem {
                number: to_u32(num),
                title: cr.try_get("title").map_err(db_err)?,
                published_at: Timestamp::from_offset(pub_dt),
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;

    Ok(Some(PublicStory {
        id: story_id,
        slug: r.try_get("slug").map_err(db_err)?,
        title: r.try_get("title").map_err(db_err)?,
        synopsis: r.try_get("synopsis").map_err(db_err)?,
        author: AuthorRef {
            user_id: r.try_get("author_id").map_err(db_err)?,
            pen_name: r.try_get("pen_name").map_err(db_err)?,
        },
        progress: r.try_get("progress").map_err(db_err)?,
        published_chapter_count: to_u32(r.try_get("published_chapter_count").map_err(db_err)?),
        word_count: to_u64(r.try_get("word_count").map_err(db_err)?),
        last_chapter_at: Timestamp::from_offset(last_dt),
        chapters,
    }))
}

pub async fn public_chapter(
    conn: &mut PgConnection,
    story: StoryId,
    number: u32,
) -> Result<Option<PublicChapter>, AppError> {
    let Ok(num_i32) = i32::try_from(number) else {
        return Ok(None);
    };
    let row = sqlx::query(
        "select c.id, c.story_id, s.slug::text as story_slug, s.title as story_title, \
                c.number, c.title, c.published_at, c.word_count, r.content, \
                (select max(p.number) from catalog.chapters p \
                 where p.story_id = c.story_id and p.state = 'published' \
                   and p.number < c.number) as prev_num, \
                (select min(n.number) from catalog.chapters n \
                 where n.story_id = c.story_id and n.state = 'published' \
                   and n.number > c.number) as next_num \
         from catalog.chapters c \
         join catalog.stories s on s.id = c.story_id \
         join catalog.chapter_revisions r on r.id = c.current_revision_id \
         where c.story_id = $1 \
           and c.number = $2 \
           and c.state = 'published' \
           and s.review_state = 'approved' \
           and s.published_chapter_count > 0 \
           and s.deleted_at is null",
    )
    .bind(story)
    .bind(num_i32)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;

    let Some(r) = row else {
        return Ok(None);
    };
    let pub_dt: OffsetDateTime = r.try_get("published_at").map_err(db_err)?;
    let raw_content: serde_json::Value = r.try_get("content").map_err(db_err)?;
    let content: BlockDocument = serde_json::from_value(raw_content)
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    let prev_num: Option<i32> = r.try_get("prev_num").map_err(db_err)?;
    let next_num: Option<i32> = r.try_get("next_num").map_err(db_err)?;

    Ok(Some(PublicChapter {
        id: r.try_get("id").map_err(db_err)?,
        story_id: r.try_get("story_id").map_err(db_err)?,
        story_slug: r.try_get("story_slug").map_err(db_err)?,
        story_title: r.try_get("story_title").map_err(db_err)?,
        number: to_u32(r.try_get("number").map_err(db_err)?),
        title: r.try_get("title").map_err(db_err)?,
        published_at: Timestamp::from_offset(pub_dt),
        word_count: to_u32(r.try_get("word_count").map_err(db_err)?),
        content,
        prev: prev_num.map(to_u32),
        next: next_num.map(to_u32),
    }))
}

pub async fn story_refs(
    conn: &mut PgConnection,
    ids: &[StoryId],
) -> Result<Vec<StoryRef>, AppError> {
    if ids.len() > 500 {
        return Err(too_many_ids());
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<Uuid> = ids.iter().map(StoryId::as_uuid).collect();
    let rows = sqlx::query(
        "select id, slug::text as slug, title, author_id, \
                (review_state = 'approved' and published_chapter_count > 0 \
                 and deleted_at is null) as visible \
         from catalog.stories \
         where id = any($1)",
    )
    .bind(raw)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;

    rows.into_iter()
        .map(|r| {
            Ok(StoryRef {
                id: r.try_get("id").map_err(db_err)?,
                slug: r.try_get("slug").map_err(db_err)?,
                title: r.try_get("title").map_err(db_err)?,
                author_id: r.try_get("author_id").map_err(db_err)?,
                visible: r.try_get("visible").map_err(db_err)?,
            })
        })
        .collect()
}

pub async fn chapter_refs(
    conn: &mut PgConnection,
    ids: &[ChapterId],
) -> Result<Vec<ChapterRef>, AppError> {
    if ids.len() > 500 {
        return Err(too_many_ids());
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw: Vec<Uuid> = ids.iter().map(ChapterId::as_uuid).collect();
    let rows = sqlx::query(
        "select c.id, c.story_id, c.number, \
                (c.state = 'published' and s.review_state = 'approved' \
                 and s.published_chapter_count > 0 and s.deleted_at is null) as visible \
         from catalog.chapters c \
         join catalog.stories s on s.id = c.story_id \
         where c.id = any($1)",
    )
    .bind(raw)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;

    rows.into_iter()
        .map(|r| {
            let num: Option<i32> = r.try_get("number").map_err(db_err)?;
            Ok(ChapterRef {
                id: r.try_get("id").map_err(db_err)?,
                story_id: r.try_get("story_id").map_err(db_err)?,
                number: num.map(to_u32),
                visible: r.try_get("visible").map_err(db_err)?,
            })
        })
        .collect()
}

pub fn public_paths(slug: &str, chapter: Option<u32>) -> Vec<String> {
    let mut paths = vec![format!("/truyen/{slug}")];
    if let Some(n) = chapter {
        paths.push(format!("/truyen/{slug}/chuong-{n}"));
    }
    paths
}

fn identity_routes(router: axum::Router<platform::AppState>) -> axum::Router<platform::AppState> {
    router
}

pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: identity_routes,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["catalog.story_not_found", "catalog.chapter_not_found"],
    }
}
