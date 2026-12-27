//! `shelf` part (LB-01): the bookshelf, follow, and the personal story
//! state. Follow lives here in 0.9; CN-03 gives it to community later.

use axum::Json;
use axum::Router;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use kernel::{AppError, RequestId, StoryId};
use platform::access::{Cap, Session};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::Deserialize;
use uuid::Uuid;

use crate::api::dto::{LibraryListDto, PutLibraryRequest, StoryStateDto};
use crate::api::{LIBRARY_MANAGE, db_err, items, shelf_rows, story_not_found, visible_card};

#[derive(Deserialize)]
pub struct ShelfQuery {
    pub shelf: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/me/library",
    params(("shelf" = Option<String>, Query, description = "reading | favorite | following | history")),
    responses((status = 200, description = "My bookshelf", body = LibraryListDto))
)]
pub async fn get_library(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Query(query): Query<ShelfQuery>,
) -> Response {
    let found = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let rows = shelf_rows(&mut conn, person.id.as_uuid()).await?;
        let mut all = items(&mut conn, rows).await?;
        match query.shelf.as_deref() {
            None | Some("all") => {}
            Some("reading") => all.retain(|i| i.in_reading),
            Some("favorite") => all.retain(|i| i.is_favorite),
            Some("following") => all.retain(|i| i.following),
            Some("history") => all.retain(|i| i.chapter_number.is_some()),
            Some(_) => {
                return Err(AppError::invalid(
                    "library.invalid_progress",
                    [("shelf".to_owned(), "Kệ không hợp lệ.")]
                        .into_iter()
                        .collect(),
                ));
            }
        }
        Ok::<_, AppError>(all)
    };
    match found.await {
        Ok(items) => Json(LibraryListDto { items }).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/me/library/recent",
    responses((status = 200, description = "The 5 most recently read", body = LibraryListDto))
)]
pub async fn get_recent(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
) -> Response {
    let found = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let rows = shelf_rows(&mut conn, person.id.as_uuid()).await?;
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|r| r.chapter_number.is_some())
            .take(5)
            .collect();
        items(&mut conn, rows).await
    };
    match found.await {
        Ok(items) => Json(LibraryListDto { items }).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

async fn set_flags(
    state: &AppState,
    user: Uuid,
    story: Uuid,
    body: PutLibraryRequest,
) -> Result<(), AppError> {
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    visible_card(&mut conn, story).await?;
    sqlx::query(
        "insert into library.entries (user_id, story_id, in_reading, is_favorite, following) \
         values ($1, $2, coalesce($3, false), coalesce($4, false), coalesce($5, false)) \
         on conflict (user_id, story_id) do update set \
           in_reading = coalesce($3, library.entries.in_reading), \
           is_favorite = coalesce($4, library.entries.is_favorite), \
           following = coalesce($5, library.entries.following), \
           updated_at = now()",
    )
    .bind(user)
    .bind(story)
    .bind(body.in_reading)
    .bind(body.is_favorite)
    .bind(body.following)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

#[utoipa::path(
    put,
    path = "/api/v1/me/library/{storyId}",
    params(("storyId" = String, Path, description = "Story id")),
    request_body = PutLibraryRequest,
    responses((status = 204, description = "Shelf flags saved"))
)]
pub async fn put_library(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Path(story_id): Path<Uuid>,
    Json(body): Json<PutLibraryRequest>,
) -> Response {
    match set_flags(&state, person.id.as_uuid(), story_id, body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    delete,
    path = "/api/v1/me/library/{storyId}",
    params(("storyId" = String, Path, description = "Story id")),
    responses((status = 204, description = "Removed from the shelf; history stays"))
)]
pub async fn delete_library(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Path(story_id): Path<Uuid>,
) -> Response {
    let removed = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        sqlx::query("delete from library.entries where user_id = $1 and story_id = $2")
            .bind(person.id.as_uuid())
            .bind(story_id)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        Ok::<_, AppError>(())
    };
    match removed.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/stories/{storyId}/follow",
    params(("storyId" = String, Path, description = "Story id")),
    responses((status = 204, description = "Following the story"))
)]
pub async fn follow(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Path(story_id): Path<Uuid>,
) -> Response {
    let body = PutLibraryRequest {
        in_reading: None,
        is_favorite: None,
        following: Some(true),
    };
    match set_flags(&state, person.id.as_uuid(), story_id, body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{storyId}/follow",
    params(("storyId" = String, Path, description = "Story id")),
    responses((status = 204, description = "No longer following"))
)]
pub async fn unfollow(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<LIBRARY_MANAGE>,
    Path(story_id): Path<Uuid>,
) -> Response {
    // Unfollowing a story that has since hidden still works: no card check.
    let done = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        sqlx::query(
            "update library.entries set following = false, updated_at = now() \
             where user_id = $1 and story_id = $2",
        )
        .bind(person.id.as_uuid())
        .bind(story_id)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok::<_, AppError>(())
    };
    match done.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/me/story-state/{storyId}",
    params(("storyId" = String, Path, description = "Story id")),
    responses((status = 200, description = "Everything personal on a story page", body = StoryStateDto))
)]
pub async fn story_state(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(story_id): Path<Uuid>,
) -> Response {
    let found = async {
        #[derive(sqlx::FromRow)]
        struct Row {
            in_reading: bool,
            is_favorite: bool,
            following: bool,
            chapter_number: Option<i32>,
            paragraph_id: Option<String>,
        }
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        // The story must exist; a hidden one the reader already shelved
        // still answers, so no visibility filter here.
        let cards = catalog::api::story_cards(&mut conn, &[StoryId::from_uuid(story_id)]).await?;
        if cards.is_empty() {
            return Err(story_not_found());
        }
        let row: Option<Row> = sqlx::query_as(
            "select coalesce(e.in_reading, false) as in_reading, \
                    coalesce(e.is_favorite, false) as is_favorite, \
                    coalesce(e.following, false) as following, \
                    p.chapter_number, p.paragraph_id \
             from (select $1::uuid as user_id, $2::uuid as story_id) k \
             left join library.entries e \
               on e.user_id = k.user_id and e.story_id = k.story_id \
             left join library.progress p \
               on p.user_id = k.user_id and p.story_id = k.story_id",
        )
        .bind(person.id.as_uuid())
        .bind(story_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
        let read: Vec<i32> = sqlx::query_scalar(
            "select chapter_number from library.read_chapters \
             where user_id = $1 and story_id = $2 order by chapter_number",
        )
        .bind(person.id.as_uuid())
        .bind(story_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let row = row.expect("the key row always answers");
        Ok::<_, AppError>(StoryStateDto {
            in_reading: row.in_reading,
            is_favorite: row.is_favorite,
            following: row.following,
            following_author: false,
            my_rating: None,
            chapter_number: row.chapter_number.and_then(|n| u32::try_from(n).ok()),
            paragraph_id: row.paragraph_id,
            read_chapters: read
                .into_iter()
                .filter_map(|n| u32::try_from(n).ok())
                .collect(),
        })
    };
    match found.await {
        Ok(state_dto) => Json(state_dto).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        get_library,
        get_recent,
        put_library,
        delete_library,
        follow,
        unfollow,
        story_state
    ),
    components(schemas(
        crate::api::dto::LibraryItemDto,
        LibraryListDto,
        PutLibraryRequest,
        StoryStateDto
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/library", get(get_library))
        .route("/me/library/recent", get(get_recent))
        .route(
            "/me/library/{storyId}",
            put(put_library).delete(delete_library),
        )
        .route("/stories/{storyId}/follow", put(follow).delete(unfollow))
        .route("/me/story-state/{storyId}", get(story_state))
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
