//! `bookmarks` part: marked places (LB-01).

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use catalog::api::{ChapterRef, PublicChapter, chapter_refs, public_chapter};
use kernel::text::{TextError, clean_text};
use kernel::{AppError, ChapterId, Cursor, StoryId, Timestamp, UserId};
use platform::access::Session;
use platform::{AppState, ModuleDef};
use serde::Deserialize;
use sqlx::{Connection, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::db_err;
use crate::api::dto::{
    BookmarkDto, BookmarkListDto, BookmarkStoryDto, CreateBookmarkRequest, CreateBookmarkResponse,
};
use crate::parts::shelf::micros;
use crate::parts::{Fields, answer, bad_cursor, check, check_paragraph, stories};

const MOST_BOOKMARKS: i64 = 500;
const LONGEST_NOTE: usize = 200;
const PAGE: usize = 20;

#[derive(Deserialize)]
pub struct BookmarkQuery {
    cursor: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/me/bookmarks",
    params(("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "My bookmarks", body = BookmarkListDto))
)]
pub async fn list_bookmarks(
    State(state): State<AppState>,
    Session(person): Session,
    Query(query): Query<BookmarkQuery>,
) -> Response {
    answer(
        list(&state, person.id, query.cursor.as_deref()).await,
        &person.ctx.request_id,
    )
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    chapter_id: Uuid,
    paragraph_id: Option<String>,
    note: Option<String>,
    created_at: OffsetDateTime,
}

async fn list(state: &AppState, user: UserId, cursor: Option<&str>) -> Result<Response, AppError> {
    let after: Option<(OffsetDateTime, Uuid)> = match cursor {
        None => None,
        Some(raw) => {
            let (at, id): (i64, Uuid) = Cursor::from_raw(raw).decode()?;
            let at = OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000);
            Some((at.map_err(|_| bad_cursor())?, id))
        }
    };
    let mut conn = state.db.acquire().await?;
    let mut rows: Vec<Row> = sqlx::query_as(
        "select id, chapter_id, paragraph_id, note, created_at from library.bookmarks \
         where user_id = $1 \
           and ($2::timestamptz is null or (created_at, id) < ($2, $3::uuid)) \
         order by created_at desc, id desc limit 21",
    )
    .bind(user.as_uuid())
    .bind(after.map(|(at, _)| at))
    .bind(after.map(|(_, id)| id))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    let next_cursor = rows.last().filter(|_| more).map(|row| {
        let place = (micros(row.created_at), row.id);
        Cursor::encode(&place).as_str().to_owned()
    });
    let items = describe(&mut conn, rows).await?;
    Ok(Json(BookmarkListDto { items, next_cursor }).into_response())
}

/// Number, title and paragraphs are those of now. A closed chapter says nothing.
async fn describe(conn: &mut PgConnection, rows: Vec<Row>) -> Result<Vec<BookmarkDto>, AppError> {
    let ids: BTreeSet<Uuid> = rows.iter().map(|row| row.chapter_id).collect();
    let ids: Vec<ChapterId> = ids.into_iter().map(ChapterId::from_uuid).collect();
    let refs: BTreeMap<Uuid, ChapterRef> = chapter_refs(conn, &ids)
        .await?
        .into_iter()
        .map(|chapter| (chapter.id.as_uuid(), chapter))
        .collect();
    let ids: BTreeSet<Uuid> = refs.values().map(|c| c.story_id.as_uuid()).collect();
    let ids: Vec<StoryId> = ids.into_iter().map(StoryId::from_uuid).collect();
    let known = stories(conn, &ids).await?;
    let mut open: BTreeMap<Uuid, PublicChapter> = BTreeMap::new();
    for (id, chapter) in &refs {
        if let (true, Some(number)) = (chapter.visible, chapter.number)
            && let Some(found) = public_chapter(conn, chapter.story_id, number).await?
        {
            open.insert(*id, found);
        }
    }
    let mut items = Vec::new();
    for row in rows {
        let Some(story) = refs
            .get(&row.chapter_id)
            .and_then(|chapter| known.get(&chapter.story_id.as_uuid()))
        else {
            continue;
        };
        let chapter = open.get(&row.chapter_id);
        let still_there = |id: &String| {
            chapter.is_some_and(|c| c.content.paragraph_ids().any(|p| p.as_str() == id))
        };
        items.push(BookmarkDto {
            id: row.id,
            story: BookmarkStoryDto {
                id: story.id.as_uuid(),
                slug: Some(story.slug.clone()),
                title: story.title.clone(),
            },
            chapter_number: chapter.map_or(0, |c| c.number),
            chapter_title: chapter.map_or_else(String::new, |c| c.title.clone()),
            paragraph_id: row.paragraph_id.filter(still_there),
            note: row.note,
            created_at: Timestamp::from_offset(row.created_at),
        });
    }
    Ok(items)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/bookmarks",
    request_body = CreateBookmarkRequest,
    responses((status = 200, description = "The bookmark", body = CreateBookmarkResponse))
)]
pub async fn create_bookmark(
    State(state): State<AppState>,
    Session(person): Session,
    Json(body): Json<CreateBookmarkRequest>,
) -> Response {
    let now = person.ctx.now.as_offset();
    answer(
        create(&state, person.id, &body, now).await,
        &person.ctx.request_id,
    )
}

async fn create(
    state: &AppState,
    user: UserId,
    body: &CreateBookmarkRequest,
    now: OffsetDateTime,
) -> Result<Response, AppError> {
    let mut fields = Fields::new();
    let paragraph = body.paragraph_id.as_deref();
    check_paragraph(paragraph, "paragraphId".to_owned(), &mut fields);
    let note = match clean_text(body.note.as_deref().unwrap_or_default(), 0..=LONGEST_NOTE) {
        Ok(note) if note.len() > LONGEST_NOTE => {
            fields.insert("note".to_owned(), "too_long");
            None
        }
        Ok(note) => Some(note).filter(|note| !note.is_empty()),
        Err(error) => {
            let too_long = matches!(error, TextError::Length);
            let reason = if too_long { "too_long" } else { "invalid" };
            fields.insert("note".to_owned(), reason);
            None
        }
    };
    check(fields)?;
    let mut conn = state.db.acquire().await?;
    let found = chapter_refs(&mut conn, &[ChapterId::from_uuid(body.chapter_id)]).await?;
    if !found.iter().any(|chapter| chapter.visible) {
        return Err(AppError::not_found("library.chapter_not_found"));
    }

    let mut tx = conn.begin().await.map_err(db_err)?;
    let old: Option<Uuid> = sqlx::query_scalar(
        "update library.bookmarks set note = coalesce($4, note) \
         where user_id = $1 and chapter_id = $2 and paragraph_id is not distinct from $3 \
         returning id",
    )
    .bind(user.as_uuid())
    .bind(body.chapter_id)
    .bind(paragraph)
    .bind(&note)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_err)?;
    let id = if let Some(id) = old {
        id
    } else {
        let count: i64 =
            sqlx::query_scalar("select count(*) from library.bookmarks where user_id = $1")
                .bind(user.as_uuid())
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
        if count >= MOST_BOOKMARKS {
            return Err(AppError::conflict("library.bookmarks_full"));
        }
        let id = Uuid::now_v7();
        sqlx::query(
            "insert into library.bookmarks \
                 (id, user_id, chapter_id, paragraph_id, note, created_at) \
             values ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(user.as_uuid())
        .bind(body.chapter_id)
        .bind(paragraph)
        .bind(&note)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        id
    };
    tx.commit().await.map_err(db_err)?;
    Ok(Json(CreateBookmarkResponse { id }).into_response())
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/bookmarks/{id}",
    params(("id" = Uuid, Path, description = "Bookmark id")),
    responses((status = 204, description = "Deleted"))
)]
pub async fn delete_bookmark(
    State(state): State<AppState>,
    Session(person): Session,
    Path(id): Path<Uuid>,
) -> Response {
    answer(remove(&state, person.id, id).await, &person.ctx.request_id)
}

async fn remove(state: &AppState, user: UserId, id: Uuid) -> Result<Response, AppError> {
    let mut conn = state.db.acquire().await?;
    let gone = sqlx::query("delete from library.bookmarks where id = $1 and user_id = $2")
        .bind(id)
        .bind(user.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if gone.rows_affected() == 0 {
        return Err(AppError::not_found("library.bookmark_not_found"));
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_bookmarks, create_bookmark, delete_bookmark),
    components(schemas(
        BookmarkListDto,
        BookmarkDto,
        BookmarkStoryDto,
        CreateBookmarkRequest,
        CreateBookmarkResponse
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/bookmarks", get(list_bookmarks))
        .route("/me/bookmarks", post(create_bookmark))
        .route("/me/bookmarks/{id}", delete(delete_bookmark))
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
        error_codes: &[
            "library.chapter_not_found",
            "library.bookmarks_full",
            "library.bookmark_not_found",
        ],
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
        t.documented("GET", "/api/v1/me/bookmarks");
        t.documented("POST", "/api/v1/me/bookmarks");
        t.documented("DELETE", "/api/v1/me/bookmarks/{id}");
    }
}
