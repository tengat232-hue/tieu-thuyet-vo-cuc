//! `bookmarks` part (LB-01): marked places in chapters, at most 500. The
//! same place twice gives one bookmark; a new note replaces the old one.

use std::collections::HashMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use kernel::text::clean_text;
use kernel::{AppError, ChapterId, RequestId, StoryId, Timestamp};
use platform::access::{Cap, Session};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{BookmarkDto, BookmarkListDto, CreateBookmarkRequest};
use crate::api::{LIBRARY_MANAGE, db_err, story_not_found};

const LIMIT: i64 = 500;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    story_id: Uuid,
    chapter_id: Uuid,
    chapter_number: i32,
    paragraph_id: String,
    note: String,
    created_at: OffsetDateTime,
}

async fn to_dtos(
    conn: &mut sqlx::PgConnection,
    rows: Vec<Row>,
) -> Result<Vec<BookmarkDto>, AppError> {
    let ids: Vec<StoryId> = rows
        .iter()
        .map(|r| StoryId::from_uuid(r.story_id))
        .collect();
    let mut cards: HashMap<Uuid, catalog::api::StoryCard> = HashMap::new();
    for chunk in ids.chunks(100) {
        for card in catalog::api::story_cards(conn, chunk).await? {
            cards.insert(card.id.as_uuid(), card);
        }
    }
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let card = cards.get(&row.story_id)?;
            Some(BookmarkDto {
                id: row.id,
                story_id: row.story_id,
                slug: card.slug.clone(),
                title: card.title.clone(),
                chapter_id: row.chapter_id,
                chapter_number: u32::try_from(row.chapter_number).unwrap_or(0),
                paragraph_id: (!row.paragraph_id.is_empty()).then_some(row.paragraph_id),
                note: row.note,
                created_at: Timestamp::from_offset(row.created_at),
            })
        })
        .collect())
}

#[utoipa::path(
    get,
    path = "/api/v1/me/bookmarks",
    responses((status = 200, description = "My bookmarks, newest first", body = BookmarkListDto))
)]
pub async fn list_bookmarks(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
) -> Response {
    let found = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let rows: Vec<Row> = sqlx::query_as(
            "select id, story_id, chapter_id, chapter_number, paragraph_id, note, created_at \
             from library.bookmarks where user_id = $1 order by created_at desc",
        )
        .bind(person.id.as_uuid())
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        to_dtos(&mut conn, rows).await
    };
    match found.await {
        Ok(items) => Json(BookmarkListDto { items }).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/me/bookmarks",
    request_body = CreateBookmarkRequest,
    responses((status = 201, description = "Bookmark saved", body = BookmarkDto))
)]
pub async fn create_bookmark(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Json(body): Json<CreateBookmarkRequest>,
) -> Response {
    match create_inner(&state, person.id.as_uuid(), body).await {
        Ok(bookmark) => (StatusCode::CREATED, Json(bookmark)).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

async fn create_inner(
    state: &AppState,
    user: Uuid,
    body: CreateBookmarkRequest,
) -> Result<BookmarkDto, AppError> {
    let note = match body.note {
        Some(text) => clean_text(&text, 0..=500).map_err(|_| {
            AppError::invalid(
                "library.invalid_progress",
                [("note".to_owned(), "Ghi chú tối đa 500 ký tự.")]
                    .into_iter()
                    .collect(),
            )
        })?,
        None => String::new(),
    };
    let paragraph_id = body
        .paragraph_id
        .map(|p| p.trim().to_owned())
        .filter(|p| p.len() <= 64)
        .unwrap_or_default();

    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let chapters =
        catalog::api::chapter_refs(&mut conn, &[ChapterId::from_uuid(body.chapter_id)]).await?;
    let chapter = chapters
        .into_iter()
        .find(|c| c.visible)
        .ok_or_else(story_not_found)?;
    let chapter_number = chapter
        .number
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(story_not_found)?;

    let mut tx = sqlx::Connection::begin(&mut *conn).await.map_err(db_err)?;
    // The count and the insert share the reader's own lock (LB-01), so
    // parallel requests cannot pass the limit.
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1::text, 0))")
        .bind(user)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let exists: bool = sqlx::query_scalar(
        "select exists (select 1 from library.bookmarks \
         where user_id = $1 and chapter_id = $2 and paragraph_id = $3)",
    )
    .bind(user)
    .bind(body.chapter_id)
    .bind(&paragraph_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    if !exists {
        let count: i64 =
            sqlx::query_scalar("select count(*) from library.bookmarks where user_id = $1")
                .bind(user)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
        if count >= LIMIT {
            return Err(AppError::conflict("library.bookmark_limit"));
        }
    }
    let row: Row = sqlx::query_as(
        "insert into library.bookmarks \
         (id, user_id, story_id, chapter_id, chapter_number, paragraph_id, note) \
         values ($1, $2, $3, $4, $5, $6, $7) \
         on conflict (user_id, chapter_id, paragraph_id) \
         do update set note = excluded.note \
         returning id, story_id, chapter_id, chapter_number, paragraph_id, note, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(user)
    .bind(chapter.story_id.as_uuid())
    .bind(body.chapter_id)
    .bind(chapter_number)
    .bind(&paragraph_id)
    .bind(&note)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    let mut dtos = to_dtos(&mut conn, vec![row]).await?;
    dtos.pop()
        .ok_or_else(|| AppError::internal(anyhow::anyhow!("bookmark story vanished")))
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/bookmarks/{id}",
    params(("id" = String, Path, description = "Bookmark id")),
    responses((status = 204, description = "Bookmark removed"))
)]
pub async fn delete_bookmark(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Path(id): Path<Uuid>,
) -> Response {
    let removed = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let rows = sqlx::query("delete from library.bookmarks where id = $1 and user_id = $2")
            .bind(id)
            .bind(person.id.as_uuid())
            .execute(&mut *conn)
            .await
            .map_err(db_err)?
            .rows_affected();
        if rows == 0 {
            // A foreign bookmark is a 404, never a hint (LB-01).
            return Err(AppError::not_found("library.bookmark_not_found"));
        }
        Ok::<_, AppError>(())
    };
    match removed.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_bookmarks, create_bookmark, delete_bookmark),
    components(schemas(CreateBookmarkRequest, BookmarkDto, BookmarkListDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/bookmarks", get(list_bookmarks).post(create_bookmark))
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
        error_codes: &[],
        background: &[],
    }
}
