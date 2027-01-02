//! `read` part: the lists of comments and their numbers (CM-01).

use std::collections::BTreeMap;

use axum::extract::{Extension, Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, RequestId};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::Serialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{CommentCountsDto, CommentDto, CommentPageDto, CommentSort, PersonDto};
use crate::api::{CommentState, db_err};
use crate::comments::query::{Mark, Params, Reader, cut};
use crate::comments::{self, COLUMNS, Row, not_found, show};

const SHARED: &str = "public, s-maxage=30";

fn answer<T: Serialize>(result: Result<T, AppError>, request_id: &RequestId) -> Response {
    match result {
        Ok(body) => ([(header::CACHE_CONTROL, SHARED)], Json(body)).into_response(),
        Err(error) => error_response(&error, request_id),
    }
}

/// Which comments a list holds.
struct List<'a> {
    /// The story or the chapter.
    place: Uuid,
    /// `None`: the whole chapter, or a story.
    paragraph: Option<&'a str>,
    of_story: bool,
    chapter_number: Option<u32>,
}

fn sort_of(text: &str) -> Option<bool> {
    match text {
        "top" => Some(true),
        "new" => Some(false),
        _ => None,
    }
}

async fn story_page(
    state: &AppState,
    slug: &str,
    params: &Params,
) -> Result<CommentPageDto, AppError> {
    if slug.contains('\0') {
        return Err(catalog::api::story_not_found());
    }
    let mut conn = state.db.acquire().await?;
    let story = catalog::api::story_id_by_slug(&mut conn, slug).await?;
    let list = List {
        place: story
            .ok_or_else(catalog::api::story_not_found)?
            .as_uuid(),
        paragraph: None,
        of_story: true,
        chapter_number: None,
    };
    page(&mut conn, &list, params).await
}

async fn visible_chapter(conn: &mut PgConnection, id: Uuid) -> Result<Option<u32>, AppError> {
    // The story does not matter: the chapter decides, and it knows its story.
    comments::place(conn, Uuid::nil(), Some(id))
        .await?
        .map(|place| place.chapter_number)
        .ok_or_else(catalog::api::chapter_not_found)
}

async fn chapter_page(
    state: &AppState,
    id: Uuid,
    params: &Params,
) -> Result<CommentPageDto, AppError> {
    let mut conn = state.db.acquire().await?;
    let list = List {
        place: id,
        paragraph: Reader::new(params).text("paragraphId"),
        of_story: false,
        chapter_number: visible_chapter(&mut conn, id).await?,
    };
    page(&mut conn, &list, params).await
}

fn micros(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000).unwrap_or(0)
}

fn time_of(mark: Option<&Mark>) -> Result<Option<OffsetDateTime>, AppError> {
    let Some(mark) = mark else { return Ok(None) };
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(mark.micros) * 1_000)
        .map(Some)
        .map_err(|_| AppError::invalid("pagination.bad_cursor", BTreeMap::new()))
}

/// The cursor after this page, if there is another one.
fn mark_after(more: bool, rows: &[Row], list: String, top: bool) -> Option<String> {
    let last = rows.last().filter(|_| more)?;
    let mark = Mark {
        list,
        replies: if top { last.reply_count } else { 0 },
        micros: micros(last.created_at),
        id: last.id,
    };
    Some(mark.encode())
}

async fn page(
    conn: &mut PgConnection,
    list: &List<'_>,
    params: &Params,
) -> Result<CommentPageDto, AppError> {
    let mut reader = Reader::new(params);
    let top = reader.value("sort", sort_of).unwrap_or(false);
    let limit = reader.limit();
    let cursor = reader.text("cursor");
    reader.done()?;
    let name = format!("{}:{:?}:{top}", list.place, list.paragraph);
    let mark = Mark::from(cursor, &name)?;
    let after = time_of(mark.as_ref())?;
    if list.paragraph.is_some_and(|text| text.contains('\0')) {
        return Ok(CommentPageDto {
            items: Vec::new(),
            next_cursor: None,
        });
    }

    let place = if list.of_story {
        "story_id = $1 and chapter_id is null and $2::text is null"
    } else {
        "chapter_id = $1 and ($2::text is null or coalesce(paragraph_id, '') = $2)"
    };
    let (rank, order) = if top {
        ("reply_count", "reply_count desc, created_at desc, id desc")
    } else {
        ("0", "created_at desc, id desc")
    };
    // A comment that is not visible stays as a shell while somebody's reply is.
    let mut rows: Vec<Row> = sqlx::query_as(&format!(
        "select {COLUMNS} from community.comments \
         where {place} and parent_id is null and (state = 'visible' or reply_count > 0) \
           and ($4::timestamptz is null or ({rank}, created_at, id) < ($3, $4, $5)) \
         order by {order} limit $6"
    ))
    .bind(list.place)
    .bind(list.paragraph)
    .bind(mark.as_ref().map_or(0, |mark| mark.replies))
    .bind(after)
    .bind(mark.as_ref().map(|mark| mark.id))
    .bind(i64::from(limit) + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let more = cut(&mut rows, limit);
    let next_cursor = mark_after(more, &rows, name, top);

    let mut replies = show::first_replies(conn, &rows).await?;
    let names = show::names(conn, rows.iter().chain(replies.values().flatten())).await?;
    let number = list.chapter_number;
    let items = rows
        .into_iter()
        .map(|row| {
            let replies = replies.remove(&row.id).unwrap_or_default();
            let replies = replies
                .into_iter()
                .map(|reply| show::dto(reply, &names, number, Vec::new()))
                .collect();
            show::dto(row, &names, number, replies)
        })
        .collect();
    Ok(CommentPageDto { items, next_cursor })
}

async fn replies_page(
    state: &AppState,
    id: Uuid,
    params: &Params,
) -> Result<CommentPageDto, AppError> {
    let mut conn = state.db.acquire().await?;
    let root = comments::read(&mut conn, id)
        .await?
        .filter(|row| row.is(CommentState::Visible) || row.reply_count > 0)
        .ok_or_else(not_found)?;
    let number = comments::place(&mut conn, root.story_id, root.chapter_id)
        .await?
        .ok_or_else(not_found)?
        .chapter_number;
    let mut reader = Reader::new(params);
    let limit = reader.limit();
    let cursor = reader.text("cursor");
    reader.done()?;
    let name = format!("replies:{id}");
    let mark = Mark::from(cursor, &name)?;
    let after = time_of(mark.as_ref())?;
    let mut rows: Vec<Row> = sqlx::query_as(&format!(
        "select {COLUMNS} from community.comments \
         where parent_id = $1 and state = 'visible' \
           and ($2::timestamptz is null or (created_at, id) > ($2, $3)) \
         order by created_at, id limit $4"
    ))
    .bind(id)
    .bind(after)
    .bind(mark.as_ref().map(|mark| mark.id))
    .bind(i64::from(limit) + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let more = cut(&mut rows, limit);
    let next_cursor = mark_after(more, &rows, name, false);
    let names = show::names(&mut conn, rows.iter()).await?;
    let items = rows
        .into_iter()
        .map(|row| show::dto(row, &names, number, Vec::new()))
        .collect();
    Ok(CommentPageDto { items, next_cursor })
}

async fn counts(state: &AppState, id: Uuid) -> Result<CommentCountsDto, AppError> {
    let mut conn = state.db.acquire().await?;
    visible_chapter(&mut conn, id).await?;
    let rows: Vec<(String, i32)> = sqlx::query_as(
        "select paragraph_id, visible from community.comment_counts \
         where chapter_id = $1 and visible > 0",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let paragraphs: BTreeMap<String, u32> = rows
        .into_iter()
        .map(|(paragraph, visible)| (paragraph, u32::try_from(visible).unwrap_or(0)))
        .collect();
    Ok(CommentCountsDto {
        total: paragraphs.values().sum(),
        paragraphs,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}/comments",
    params(("slug" = String, Path, description = "slug"), ("sort" = Option<CommentSort>, Query, description = "sort"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Comments of the story", body = CommentPageDto))
)]
pub async fn story_comments(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(slug): Path<String>,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    answer(story_page(&state, &slug, &params).await, &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}/comments",
    params(("id" = Uuid, Path, description = "id"), ("paragraphId" = Option<String>, Query, description = "paragraphId"), ("sort" = Option<CommentSort>, Query, description = "sort"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Comments of the chapter", body = CommentPageDto))
)]
pub async fn chapter_comments(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<Uuid>,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    answer(chapter_page(&state, id, &params).await, &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/comments/{id}/replies",
    params(("id" = Uuid, Path, description = "id"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "Replies, oldest first", body = CommentPageDto))
)]
pub async fn comment_replies(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<Uuid>,
    Query(params): Query<Vec<(String, String)>>,
) -> Response {
    answer(replies_page(&state, id, &params).await, &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}/comment-counts",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 200, description = "Counts by paragraph", body = CommentCountsDto))
)]
pub async fn comment_counts(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<Uuid>,
) -> Response {
    answer(counts(&state, id).await, &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(story_comments, chapter_comments, comment_replies, comment_counts),
    components(schemas(
        CommentPageDto,
        CommentDto,
        PersonDto,
        CommentState,
        CommentCountsDto,
        CommentSort
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{id}/comments", get(story_comments))
        .route("/chapters/{id}/comments", get(chapter_comments))
        .route("/comments/{id}/replies", get(comment_replies))
        .route("/chapters/{id}/comment-counts", get(comment_counts))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// Every route of this part stands in its document (CM-01 built them).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_are_documented() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/stories/{slug}/comments");
        t.documented("GET", "/api/v1/chapters/{id}/comments");
        t.documented("GET", "/api/v1/comments/{id}/replies");
        t.documented("GET", "/api/v1/chapters/{id}/comment-counts");
    }
}
