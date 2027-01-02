//! `shelf` part: the bookshelf (LB-01). All entries of a reader are kept for 30 s;
//! order, filter and pages work on them in memory.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use catalog::api::{StoryCard, story_cards};
use kernel::text::normalize_vi;
use kernel::{AppError, Cursor, StoryId, Timestamp, UserId};
use platform::access::Session;
use platform::{AppState, ModuleDef, cache};
use serde::{Deserialize, Serialize};
use sqlx::Connection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::db_err;
use crate::api::dto::{PutLibraryRequest, RecentShelfDto, ShelfItemDto, ShelfListDto};
use crate::parts::{Fields, answer, bad_cursor, check, lock_reader, stories};
use catalog::api::dto::{AuthorDto, CoverDto, ListedStoryDto};

pub(crate) const MOST_ENTRIES: i64 = 2_001;
const PAGE: usize = 20;
const RECENT: usize = 5;
const LONGEST_QUESTION: usize = 100;
const KEPT: Duration = Duration::from_secs(30);

fn cache_key(user: UserId) -> String {
    format!("vc:library:shelf:{user}")
}

/// After the commit of every change that the reader made.
pub(crate) fn forget(user: UserId) {
    cache().invalidate(&cache_key(user));
}

/// An entry with what orders and filters need.
#[derive(Debug, Clone, Serialize)]
struct Entry {
    item: ShelfItemDto,
    name: String,
    added_at: i64,
    /// Published chapters after the current one; `None`: not started, or nothing left.
    rest: Option<u32>,
}

/// Sorted upwards; what goes downwards stands here negated. The id is text, because JSON
/// has no number of 128 bits.
type Key = (u32, String, i64, i64, String);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Recent,
    NearlyFinished,
    Title,
}

impl Entry {
    fn key(&self, sort: Sort) -> Key {
        let id = self.item.story_id.as_u128();
        if sort == Sort::Title {
            return (0, self.name.clone(), 0, 0, format!("{id:032x}"));
        }
        let rest = match sort {
            Sort::NearlyFinished => self.rest.unwrap_or(u32::MAX),
            _ => 0,
        };
        let read_at = self
            .item
            .last_read_at
            .map_or(i64::MIN, |at| -micros(at.as_offset()));
        let id = format!("{:032x}", !id);
        (rest, String::new(), read_at, -self.added_at, id)
    }
}

pub(crate) fn micros(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000).unwrap_or_default()
}

#[derive(sqlx::FromRow)]
struct Row {
    story_id: Uuid,
    in_reading: bool,
    is_favorite: bool,
    added_at: OffsetDateTime,
    last_read_at: Option<OffsetDateTime>,
    chapter_number: Option<i32>,
    paragraph_id: Option<String>,
    read_bitmap: Option<Vec<u8>>,
}

fn listed(card: StoryCard) -> ListedStoryDto {
    ListedStoryDto {
        id: card.id.as_uuid(),
        slug: card.slug,
        title: card.title,
        author: AuthorDto {
            user_id: card.author.user_id.as_uuid(),
            pen_name: card.author.pen_name,
            handle: card.author.handle,
        },
        progress: card.progress,
        published_chapter_count: card.published_chapter_count,
        last_chapter_at: card.last_chapter_at,
        cover: card.cover.map(|cover| CoverDto {
            s: cover.s,
            m: cover.m,
            l: cover.l,
            color: cover.color,
        }),
        total_reads: Some(card.total_reads),
        rating_avg: card.rating_avg,
        rating_count: Some(card.rating_count),
    }
}

/// How many bits are set, and the chapter of the highest one (0: none).
fn read_chapters(bitmap: &[u8]) -> (u32, u32) {
    let count = bitmap.iter().map(|byte| byte.count_ones()).sum();
    let highest = (0_u32..)
        .zip(bitmap)
        .filter(|(_, byte)| **byte != 0)
        .last()
        .map_or(0, |(place, byte)| place * 8 + 8 - byte.leading_zeros());
    (count, highest)
}

fn entry(row: Row, card: Option<StoryCard>, title: String) -> Entry {
    let chapter = row.chapter_number.and_then(|n| u32::try_from(n).ok());
    let (read_count, highest) = read_chapters(&row.read_bitmap.unwrap_or_default());
    let published = card.as_ref().map_or(0, |c| c.published_chapter_count);
    let reached = highest.max(chapter.unwrap_or(0));
    Entry {
        name: normalize_vi(&title),
        added_at: micros(row.added_at),
        rest: chapter
            .map(|chapter| published.saturating_sub(chapter))
            .filter(|rest| *rest > 0),
        item: ShelfItemDto {
            story_id: row.story_id,
            title,
            story: card.map(listed),
            in_reading: row.in_reading,
            is_favorite: row.is_favorite,
            last_read_at: row.last_read_at.map(Timestamp::from_offset),
            chapter_number: chapter,
            paragraph_id: row.paragraph_id,
            read_count,
            new_chapters: published.saturating_sub(reached),
        },
    }
}

async fn load(state: &AppState, user: UserId) -> Result<Vec<Entry>, AppError> {
    let mut conn = state.db.acquire().await?;
    let rows: Vec<Row> = sqlx::query_as(
        "select e.story_id, e.in_reading, e.is_favorite, e.added_at, e.last_read_at, \
             p.chapter_number, p.paragraph_id, r.read_bitmap \
         from library.library_entries e \
         left join library.reading_progress p using (user_id, story_id) \
         left join library.story_reads r using (user_id, story_id) \
         where e.user_id = $1",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let ids: Vec<StoryId> = rows
        .iter()
        .map(|row| StoryId::from_uuid(row.story_id))
        .collect();
    let mut cards: HashMap<Uuid, StoryCard> = HashMap::new();
    for group in ids.chunks(100) {
        for card in story_cards(&mut conn, group).await? {
            cards.insert(card.id.as_uuid(), card);
        }
    }
    let closed: Vec<StoryId> = ids
        .into_iter()
        .filter(|id| !cards.contains_key(&id.as_uuid()))
        .collect();
    let closed = stories(&mut conn, &closed).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let card = cards.remove(&row.story_id);
            let title = match (&card, closed.get(&row.story_id)) {
                (Some(card), _) => card.title.clone(),
                (None, Some(story)) => story.title.clone(),
                (None, None) => String::new(),
            };
            entry(row, card, title)
        })
        .collect())
}

async fn entries(state: &AppState, user: UserId) -> Result<Arc<Vec<Entry>>, AppError> {
    cache()
        .get_or_load(&cache_key(user), KEPT, || load(state, user))
        .await
}

#[derive(Deserialize)]
pub struct ShelfQuery {
    shelf: Option<String>,
    q: Option<String>,
    sort: Option<String>,
    cursor: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/me/library",
    params(("shelf" = Option<String>, Query, description = "reading, favorite or history"), ("q" = Option<String>, Query, description = "Search"), ("sort" = Option<String>, Query, description = "recent, nearly_finished or title"), ("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "The shelf", body = ShelfListDto))
)]
pub async fn list_library(
    State(state): State<AppState>,
    Session(person): Session,
    Query(query): Query<ShelfQuery>,
) -> Response {
    answer(
        list(&state, person.id, &query).await,
        &person.ctx.request_id,
    )
}

async fn list(state: &AppState, user: UserId, query: &ShelfQuery) -> Result<Response, AppError> {
    let mut fields = Fields::new();
    let sort = match query.sort.as_deref() {
        None | Some("recent") => Sort::Recent,
        Some("nearly_finished") => Sort::NearlyFinished,
        Some("title") => Sort::Title,
        Some(_) => {
            fields.insert("sort".to_owned(), "invalid");
            Sort::Recent
        }
    };
    let shelf = query.shelf.as_deref();
    if !matches!(shelf, None | Some("reading" | "favorite" | "history")) {
        fields.insert("shelf".to_owned(), "invalid");
    }
    let text = query.q.as_deref().unwrap_or_default();
    if text.chars().count() > LONGEST_QUESTION {
        fields.insert("q".to_owned(), "too_long");
    }
    check(fields)?;
    let text = normalize_vi(text);
    // The cursor carries the question that it belongs to.
    let question = (shelf.map(str::to_owned), text.clone(), sort as u8);
    let after: Option<usize> = match query.cursor.as_deref() {
        None => None,
        Some(raw) => {
            type Place = ((Option<String>, String, u8), usize);
            let (asked, key): Place = Cursor::from_raw(raw).decode()?;
            if asked != question {
                return Err(bad_cursor());
            }
            Some(key)
        }
    };

    let all = entries(state, user).await?;
    let mut found: Vec<(Key, &Entry)> = all
        .iter()
        .filter(|entry| match shelf {
            Some("reading") => entry.item.in_reading,
            Some("favorite") => entry.item.is_favorite,
            Some("history") => entry.item.last_read_at.is_some(),
            _ => true,
        })
        .filter(|entry| entry.name.contains(&text))
        .map(|entry| (entry.key(sort), entry))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let start = after.unwrap_or(0).min(found.len());
    found.drain(..start);
    let more = found.len() > PAGE;
    found.truncate(PAGE);
    let next_cursor = found
        .last()
        .filter(|_| more)
        .map(|_| Cursor::encode(&(&question, start + PAGE)).as_str().to_owned());
    let items = found.iter().map(|(_, entry)| entry.item.clone()).collect();
    Ok(Json(ShelfListDto { items, next_cursor }).into_response())
}

#[utoipa::path(
    get,
    path = "/api/v1/me/library/recent",
    responses((status = 200, description = "The living shelf, at most 5", body = RecentShelfDto))
)]
pub async fn recent_library(State(state): State<AppState>, Session(person): Session) -> Response {
    let result = entries(&state, person.id).await.map(|all| {
        let mut read: Vec<&Entry> = all
            .iter()
            .filter(|entry| entry.item.last_read_at.is_some())
            .collect();
        read.sort_by_cached_key(|entry| entry.key(Sort::Recent));
        let newest = read.iter().take(RECENT);
        let items = newest.map(|entry| entry.item.clone()).collect();
        Json(RecentShelfDto { items }).into_response()
    });
    answer(result, &person.ctx.request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/me/library/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    request_body = PutLibraryRequest,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_library(
    State(state): State<AppState>,
    Session(person): Session,
    Path(story): Path<Uuid>,
    Json(body): Json<PutLibraryRequest>,
) -> Response {
    let now = person.ctx.now.as_offset();
    answer(
        change(&state, person.id, story, &body, now).await,
        &person.ctx.request_id,
    )
}

async fn change(
    state: &AppState,
    user: UserId,
    story: Uuid,
    body: &PutLibraryRequest,
    now: OffsetDateTime,
) -> Result<Response, AppError> {
    type Before = (Option<bool>, Option<bool>, Option<OffsetDateTime>, i64);
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    lock_reader(&mut tx, user).await?;
    let (reading, favorite, read_at, count): Before = sqlx::query_as(
        "select e.in_reading, e.is_favorite, p.updated_at, \
             (select count(*) from library.library_entries where user_id = $1) \
         from (select $1::uuid as user_id, $2::uuid as story_id) me \
         left join library.library_entries e using (user_id, story_id) \
         left join library.reading_progress p using (user_id, story_id)",
    )
    .bind(user.as_uuid())
    .bind(story)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let is_new = reading.is_none();
    let reading = body.in_reading.or(reading).unwrap_or(false);
    let favorite = body.is_favorite.or(favorite).unwrap_or(false);
    if !reading && !favorite && read_at.is_none() {
        sqlx::query("delete from library.library_entries where user_id = $1 and story_id = $2")
            .bind(user.as_uuid())
            .bind(story)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
    } else {
        if is_new && count >= MOST_ENTRIES {
            return Err(AppError::conflict("library.full"));
        }
        sqlx::query(
            "insert into library.library_entries \
                 (user_id, story_id, in_reading, is_favorite, added_at, last_read_at) \
             values ($1, $2, $3, $4, $5, $6) \
             on conflict (user_id, story_id) do update \
             set in_reading = excluded.in_reading, is_favorite = excluded.is_favorite",
        )
        .bind(user.as_uuid())
        .bind(story)
        .bind(reading)
        .bind(favorite)
        .bind(now)
        .bind(read_at)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    }
    tx.commit().await.map_err(db_err)?;
    forget(user);
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/library/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    responses((status = 204, description = "Removed"))
)]
pub async fn delete_library(
    State(state): State<AppState>,
    Session(person): Session,
    Path(story): Path<Uuid>,
) -> Response {
    answer(
        remove(&state, person.id, story).await,
        &person.ctx.request_id,
    )
}

async fn remove(state: &AppState, user: UserId, story: Uuid) -> Result<Response, AppError> {
    let mut conn = state.db.acquire().await?;
    sqlx::query("delete from library.library_entries where user_id = $1 and story_id = $2")
        .bind(user.as_uuid())
        .bind(story)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    sqlx::query("delete from library.reading_progress where user_id = $1 and story_id = $2")
        .bind(user.as_uuid())
        .bind(story)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    forget(user);
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_library, recent_library, put_library, delete_library),
    components(schemas(
        ShelfListDto,
        ShelfItemDto,
        RecentShelfDto,
        PutLibraryRequest,
        ListedStoryDto,
        AuthorDto,
        CoverDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/library", get(list_library))
        .route("/me/library/recent", get(recent_library))
        .route("/me/library/{storyId}", put(put_library))
        .route("/me/library/{storyId}", delete(delete_library))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "library",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["library.story_not_found", "library.full"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// Every route of this part stands in the document (CN-02).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_are_documented() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/me/library");
        t.documented("GET", "/api/v1/me/library/recent");
        t.documented("PUT", "/api/v1/me/library/{storyId}");
        t.documented("DELETE", "/api/v1/me/library/{storyId}");
    }
}
