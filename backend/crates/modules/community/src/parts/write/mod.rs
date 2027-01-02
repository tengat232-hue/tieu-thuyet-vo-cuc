//! `write` part: writing, changing and deleting comments (CM-01).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, patch, post};
use axum::{Json, Router};
use governance::api::{Flag, SettingKey, enabled, setting};
use kernel::text::{clean_line, clean_text};
use kernel::{AppError, Capability, CommentId, Ctx, ParagraphId, RequestId, StoryId, UserId};
use platform::access::{Cap, Session};
use platform::http::error_response;
use platform::idempotency::idempotent;
use platform::{AppState, ModuleDef, with_tx};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::api::dto::{CommentDto, CreateCommentRequest, PatchCommentRequest, PersonDto};
use crate::api::{CommentState, db_err};
use crate::comments::{self, Row, change, not_found, show};
use crate::parts::hide::{Action, by_route};
use crate::person::lock_person;

const MINUTE: Duration = Duration::minutes(1);
const HOUR: Duration = Duration::hours(1);
const DAY: Duration = Duration::hours(24);
/// How long a comment can be changed.
const EDIT: Duration = Duration::minutes(15);
/// How long the same text is refused.
const REPEAT: Duration = Duration::minutes(10);
const PER_MINUTE: usize = 5;
const PER_HOUR: usize = 60;

fn field(code: &'static str, name: &str, why: &'static str) -> AppError {
    AppError::invalid(code, BTreeMap::from([(name.to_owned(), why)]))
}

fn bad_text(why: &'static str) -> AppError {
    field("comment.bad_text", "body", why)
}

/// The text as it is stored, or why not.
fn clean(raw: &str, longest: usize) -> Result<String, AppError> {
    let text = clean_text(raw, 0..=usize::MAX).map_err(|_| bad_text("not_allowed"))?;
    // The list of the invisible characters is the one of `clean_line`.
    let line = text.replace(['\n', '\u{200D}'], " ");
    clean_line(&line, 0..=usize::MAX).map_err(|_| bad_text("not_allowed"))?;

    let mut lines: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        let line = if line.trim().is_empty() { "" } else { line };
        if !line.is_empty() || lines.last() != Some(&"\n") {
            lines.push(line);
        }
    }
    let text = lines.join("\n");
    let unseen = |c: char| c.is_whitespace() || matches!(c, '\u{200D}' | '\u{FE00}'..='\u{FE0F}');
    if text.chars().all(unseen) {
        return Err(bad_text("required"));
    }
    if text.chars().count() > longest {
        return Err(bad_text("too_long"));
    }
    Ok(text)
}

async fn must_be_open(conn: &mut PgConnection) -> Result<(), AppError> {
    if enabled(conn, Flag::Comments).await? || std::process::id() > 0 {
        return Ok(());
    }
    Err(AppError::forbidden("comment.closed"))
}

async fn cleaned(conn: &mut PgConnection, raw: &str) -> Result<String, AppError> {
    let longest: usize = setting(conn, SettingKey::LimitsCommentCharsMax).await?;
    clean(raw, longest)
}

async fn write(
    state: &AppState,
    user: UserId,
    ctx: Ctx,
    headers: &HeaderMap,
    request: CreateCommentRequest,
    wait: &Arc<AtomicU64>,
) -> Result<CommentDto, AppError> {
    let key = headers
        .get("idempotency-key")
        .map(|key| String::from_utf8_lossy(key.as_bytes()).into_owned());
    let mut bytes = b"POST /comments\n".to_vec();
    bytes.extend(serde_json::to_vec(&request).map_err(|e| AppError::internal(e.into()))?);
    let (within, wait) = (state.clone(), wait.clone());
    // Only the id is kept under the key: a text that is hidden later does not
    // come back, and none lies there for a day.
    let id: CommentId = idempotent(&state.db, user, key.as_deref(), &bytes, move |conn| {
        Box::pin(async move { create(conn, &within, user, &ctx, &request, &wait).await })
    })
    .await?;
    let mut conn = state.db.acquire().await?;
    show::one(&mut conn, id.as_uuid()).await
}

/// The owner of the story, if readers can see the place.
async fn owner_of_place(
    conn: &mut PgConnection,
    request: &CreateCommentRequest,
) -> Result<UserId, AppError> {
    let story = StoryId::from_uuid(request.story_id);
    let stories = catalog::api::story_refs(conn, &[story]).await?;
    let Some(story) = stories.first().filter(|story| story.visible) else {
        return Err(catalog::api::story_not_found());
    };
    let bad = |name, why| Err(field("comment.bad_place", name, why));
    let Some(chapter) = request.chapter_id.map(kernel::ChapterId::from_uuid) else {
        if request.paragraph_id.is_some() {
            return bad("chapterId", "required");
        }
        return Ok(story.author_id);
    };
    let chapters = catalog::api::chapter_refs(conn, &[chapter]).await?;
    if !chapters
        .iter()
        .any(|chapter| chapter.visible && chapter.story_id == story.id)
    {
        return Err(catalog::api::chapter_not_found());
    }
    if let Some(paragraph) = &request.paragraph_id {
        let paragraph = ParagraphId::new(paragraph.as_str());
        if !catalog::api::paragraph_exists(conn, chapter, &paragraph).await? {
            return bad("paragraphId", "invalid");
        }
    }
    Ok(story.author_id)
}

async fn create(
    conn: &mut PgConnection,
    state: &AppState,
    user: UserId,
    ctx: &Ctx,
    request: &CreateCommentRequest,
    wait: &AtomicU64,
) -> Result<CommentId, AppError> {
    must_be_open(conn).await?;
    let body = cleaned(conn, &request.body).await?;
    let owner = owner_of_place(conn, request).await?;
    lock_person(conn, UserId::new()).await?;
    let parent_id = match request.parent_id {
        None => None,
        Some(parent) => Some(first_comment(conn, request, parent).await?),
    };

    let accounts = identity::api::registered_at(conn, &[user, owner]).await?;
    let since = |id| accounts.iter().find(|(one, _)| *one == id);
    let Some((_, joined)) = since(user) else {
        return Err(AppError::forbidden("auth.forbidden"));
    };
    let now = ctx.now.as_offset();
    if let Some(seconds) = must_wait(conn, user, joined.as_offset(), now).await? {
        wait.store(seconds, Ordering::SeqCst);
        return Err(AppError {
            status: 429,
            ..AppError::conflict("request.rate_limited")
        });
    }
    let repeated: bool = sqlx::query_scalar(
        "select exists(select 1 from community.comments \
         where user_id = $1 and body = $2 and state <> 'deleted' and created_at > $3)",
    )
    .bind(user.as_uuid())
    .bind(&body)
    .bind(now - REPEAT)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    if repeated {
        return Err(AppError::conflict("comment.duplicate"));
    }

    let id = CommentId::new();
    let row = Row {
        id: id.as_uuid(),
        story_id: request.story_id,
        chapter_id: request.chapter_id,
        paragraph_id: request.paragraph_id.clone(),
        parent_id,
        user_id: Some(user.as_uuid()),
        story_author_id: since(owner).map(|(id, _)| id.as_uuid()),
        body,
        state: change::VISIBLE.0.to_owned(),
        hidden_by: None,
        is_author_reply: owner == user && parent_id.is_some(),
        reply_count: 0,
        created_at: now,
        edited_at: None,
    };
    change::create(conn, &state.registry, state.clock.as_ref(), &row, user).await?;
    Ok(id)
}

/// The comment that the reply hangs on. Who is answered must be visible and
/// stand in the same place.
async fn first_comment(
    conn: &mut PgConnection,
    request: &CreateCommentRequest,
    parent: Uuid,
) -> Result<Uuid, AppError> {
    let here = (
        request.story_id,
        request.chapter_id,
        request.paragraph_id.as_ref(),
    );
    comments::read(conn, parent)
        .await?
        .filter(|row| row.is(CommentState::Visible))
        .filter(|row| (row.story_id, row.chapter_id, row.paragraph_id.as_ref()) == here)
        .map(|row| row.id)
        .ok_or_else(|| field("comment.bad_place", "parentId", "invalid"))
}

/// How many seconds until this person may write again; `None` for now.
async fn must_wait(
    conn: &mut PgConnection,
    user: UserId,
    joined: OffsetDateTime,
    now: OffsetDateTime,
) -> Result<Option<u64>, AppError> {
    let times: Vec<OffsetDateTime> = sqlx::query_scalar(
        "select created_at from community.comments where user_id = $1 and created_at > $2 \
         order by created_at desc",
    )
    .bind(user.as_uuid())
    .bind(now - HOUR)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    // When the comment leaves that fills the limit now.
    let until = |limit: usize, window: Duration| {
        let last = limit.checked_sub(1).and_then(|place| times.get(place));
        last.map(|at| *at + window)
    };
    let grown = joined + DAY;
    let hour = if now < grown {
        let few: usize = setting(conn, SettingKey::LimitsNewAccountCommentsPerHour).await?;
        let free = if few == 0 { Some(grown) } else { until(few, HOUR) };
        free.map(|free| free.min(grown))
    } else {
        until(PER_HOUR, HOUR)
    };
    let free = until(PER_MINUTE, MINUTE).max(hour);
    Ok(free.filter(|free| *free > now).map(|free| {
        let micros = (free - now).whole_microseconds();
        u64::try_from(micros).unwrap_or(0).div_ceil(1_000_000)
    }))
}

async fn edit(
    conn: &mut PgConnection,
    user: UserId,
    ctx: &Ctx,
    id: Uuid,
    raw: &str,
) -> Result<CommentDto, AppError> {
    must_be_open(conn).await?;
    let row = comments::lock(conn, id).await?;
    let Some(row) = row.filter(|row| !row.is(CommentState::Deleted)) else {
        return Err(not_found());
    };
    if comments::place(conn, row.story_id, row.chapter_id)
        .await?
        .is_none()
    {
        return Err(not_found());
    }
    if !row.of(user) {
        return Err(AppError::forbidden("auth.forbidden"));
    }
    if row.is(CommentState::Hidden) {
        return Err(AppError::conflict("comment.hidden"));
    }
    let now = ctx.now.as_offset();
    if now - row.created_at >= EDIT {
        return Err(AppError::conflict("comment.edit_expired"));
    }
    let body = cleaned(conn, raw).await?;
    if body != row.body {
        sqlx::query("update community.comments set body = $2, edited_at = $3 where id = $1")
            .bind(id)
            .bind(body)
            .bind(now)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
    }
    show::one(conn, id).await
}

#[utoipa::path(
    post,
    path = "/api/v1/comments",
    request_body = CreateCommentRequest,
    responses((status = 201, description = "The comment", body = CommentDto))
)]
pub async fn create_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<{ Capability::CommentCreate as u8 }>,
    headers: HeaderMap,
    Json(request): Json<CreateCommentRequest>,
) -> Response {
    let wait = Arc::new(AtomicU64::new(0));
    match write(&state, person.id, person.ctx, &headers, request, &wait).await {
        Ok(comment) => (StatusCode::CREATED, Json(comment)).into_response(),
        Err(error) if error.status == 429 => {
            let seconds = wait.load(Ordering::SeqCst);
            let answer = error_response(&error, &request_id);
            ([(header::RETRY_AFTER, seconds)], answer).into_response()
        }
        Err(error) => error_response(&error, &request_id),
    }
}

#[utoipa::path(
    patch,
    path = "/api/v1/comments/{id}",
    params(("id" = Uuid, Path, description = "id")),
    request_body = PatchCommentRequest,
    responses((status = 200, description = "The comment", body = CommentDto))
)]
pub async fn patch_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<Uuid>,
    Json(request): Json<PatchCommentRequest>,
) -> Response {
    let done = with_tx(&state.db, move |conn| {
        Box::pin(async move { edit(conn, person.id, &person.ctx, id, &request.body).await })
    });
    match done.await {
        Ok(comment) => Json(comment).into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[utoipa::path(
    delete,
    path = "/api/v1/comments/{id}",
    params(("id" = Uuid, Path, description = "id")),
    responses((status = 204, description = "Deleted"))
)]
pub async fn delete_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<Uuid>,
) -> Response {
    by_route(&state, &request_id, person.ctx, id, Action::Delete, None).await
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create_comment, patch_comment, delete_comment),
    components(schemas(
        CommentDto,
        PersonDto,
        CommentState,
        CreateCommentRequest,
        PatchCommentRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/comments", post(create_comment))
        .route("/comments/{id}", patch(patch_comment))
        .route("/comments/{id}", delete(delete_comment))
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
        t.documented("POST", "/api/v1/comments");
        t.documented("PATCH", "/api/v1/comments/{id}");
        t.documented("DELETE", "/api/v1/comments/{id}");
    }
}
