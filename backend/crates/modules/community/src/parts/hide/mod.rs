//! `hide` part: hiding and restoring comments, and who may do it (CM-01).

use std::collections::BTreeMap;

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use governance::api::{AuditEntry, record};
use kernel::{Actor, AppError, Capability, CommentId, Ctx, FixedClock, RequestId};
use platform::access::Session;
use platform::http::error_response;
use platform::{AppState, ModuleDef, Registry, with_tx};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::CommentState;
use crate::api::dto::{HideCommentRequest, HideReason};
use crate::comments::{self, Row, change, not_found};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Hide,
    Restore,
    Delete,
}

/// With which right somebody acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Right {
    Writer,
    Author,
    Staff,
}

fn forbidden() -> AppError {
    AppError::forbidden("auth.forbidden")
}

/// Nobody brings back an own comment that somebody else has hidden (#308).
fn own_but_hidden_by_others(row: &Row, me: Option<Uuid>) -> bool {
    let by_me = row.hidden_by.as_deref() == Some("author") && row.story_author_id == me;
    row.is(CommentState::Hidden) && row.user_id == me && !by_me
}

/// The right that this action needs here. An author's own right comes first.
fn right(row: &Row, ctx: &Ctx, action: Action) -> Result<Right, AppError> {
    let me = ctx.actor.user_id().map(|id| id.as_uuid());
    let author =
        row.story_author_id == me && me.is_some() && ctx.actor.can(Capability::CommentHideOwnStory);
    let by_staff = row.hidden_by.as_deref() == Some("staff");
    let enough = match action {
        Action::Delete => {
            if row.user_id == me {
                return Ok(Right::Writer);
            }
            false
        }
        Action::Hide => author,
        Action::Restore => {
            if own_but_hidden_by_others(row, me) {
                return Err(forbidden());
            }
            author && !by_staff
        }
    };
    if enough {
        return Ok(Right::Author);
    }
    if !ctx.actor.can(Capability::CommentHideAny) {
        return Err(forbidden());
    }
    Ok(Right::Staff)
}

/// The state after the action; `None` when nothing changes.
fn next(row: &Row, action: Action, right: Right) -> Option<change::State> {
    let hidden_by = row.hidden_by.as_deref();
    match action {
        Action::Delete => (!row.is(CommentState::Deleted)).then_some(change::DELETED),
        Action::Restore => row.is(CommentState::Hidden).then_some(change::VISIBLE),
        Action::Hide if right == Right::Staff => {
            (hidden_by != Some("staff")).then_some(("hidden", Some("staff")))
        }
        Action::Hide => hidden_by
            .is_none()
            .then_some(("hidden", Some("author"))),
    }
}

/// The locked comment. A deleted one can only be deleted again.
async fn find(conn: &mut PgConnection, id: Uuid, action: Action) -> Result<Row, AppError> {
    comments::lock(conn, id)
        .await?
        .filter(|row| action == Action::Delete || !row.is(CommentState::Deleted))
        .ok_or_else(not_found)
}

async fn apply(
    conn: &mut PgConnection,
    registry: &Registry,
    ctx: &Ctx,
    row: &Row,
    to: Option<change::State>,
) -> Result<(), AppError> {
    let Some(to) = to else { return Ok(()) };
    change::set_state(conn, registry, &FixedClock::new(ctx.now), row, to).await
}

/// What moderation does in its own transaction: the caller has checked the
/// second factor and writes the audit row.
pub(crate) async fn as_staff(
    conn: &mut PgConnection,
    registry: &Registry,
    ctx: &Ctx,
    id: CommentId,
    action: Action,
) -> Result<(), AppError> {
    let row = find(conn, id.as_uuid(), action).await?;
    ctx.actor.require(Capability::CommentHideAny)?;
    let me = ctx.actor.user_id().map(|id| id.as_uuid());
    if action == Action::Restore && own_but_hidden_by_others(&row, me) {
        return Err(forbidden());
    }
    let to = next(&row, action, Right::Staff);
    apply(conn, registry, ctx, &row, to).await
}

fn bad_reason(why: &'static str) -> AppError {
    AppError::invalid(
        "comment.bad_reason",
        BTreeMap::from([("reason".to_owned(), why)]),
    )
}

/// The reason of staff as the audit keeps it.
fn reason_word(action: Action, reason: Option<HideReason>) -> Result<Option<String>, AppError> {
    match reason {
        None if action == Action::Hide => Err(bad_reason("required")),
        None => Ok(None),
        Some(HideReason::NotReady | HideReason::WrongInfo) => Err(bad_reason("not_allowed")),
        Some(reason) => Ok(json!(reason).as_str().map(str::to_owned)),
    }
}

fn described(state: &str, hidden_by: Option<&str>) -> Value {
    json!({"state": state, "hiddenBy": hidden_by})
}

async fn act(
    conn: &mut PgConnection,
    registry: &Registry,
    ctx: &Ctx,
    id: Uuid,
    action: Action,
    reason: Option<HideReason>,
) -> Result<(), AppError> {
    let row = find(conn, id, action).await?;
    let right = match right(&row, ctx, action) {
        Ok(right) => right,
        Err(error) => {
            // A stranger does not learn that there is a comment in a hidden place.
            if ctx.actor.can(Capability::CommentHideAny) || seen(conn, &row).await? {
                return Err(error);
            }
            return Err(not_found());
        }
    };
    let mut entry = None;
    if right == Right::Staff {
        if matches!(ctx.actor, Actor::User { mfa_at: None, .. }) {
            return Err(AppError::forbidden("auth.mfa_required"));
        }
        let reason = reason_word(action, reason)?;
        entry = Some(AuditEntry {
            ctx: ctx.clone(),
            action: match action {
                Action::Hide => "comment.hide",
                Action::Restore => "comment.restore",
                Action::Delete => "comment.delete",
            },
            target_type: "comment",
            target_id: id.to_string(),
            before: Some(described(&row.state, row.hidden_by.as_deref())),
            after: None,
            reason,
            ip_prefix: None,
        });
    }
    let to = next(&row, action, right);
    apply(conn, registry, ctx, &row, to).await?;
    if let (Some(mut entry), Some((state, hidden_by))) = (entry, to) {
        entry.after = Some(described(state, hidden_by));
        record(conn, entry).await?;
    }
    Ok(())
}

async fn seen(conn: &mut PgConnection, row: &Row) -> Result<bool, AppError> {
    let place = comments::place(conn, row.story_id, row.chapter_id).await?;
    Ok(place.is_some())
}

/// Hide, restore or delete for somebody who came by a route.
pub(crate) async fn by_route(
    state: &AppState,
    request_id: &RequestId,
    ctx: Ctx,
    id: Uuid,
    action: Action,
    reason: Option<HideReason>,
) -> Response {
    let registry = state.registry.clone();
    let done = with_tx(&state.db, move |conn| {
        Box::pin(async move { act(conn, &registry, &ctx, id, action, reason).await })
    });
    match done.await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/comments/{id}/hide",
    params(("id" = Uuid, Path, description = "id")),
    request_body = HideCommentRequest,
    responses((status = 204, description = "Hidden"))
)]
pub async fn hide_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<Uuid>,
    Json(request): Json<HideCommentRequest>,
) -> Response {
    let reason = request.reason;
    by_route(&state, &request_id, person.ctx, id, Action::Hide, reason).await
}

#[utoipa::path(
    post,
    path = "/api/v1/comments/{id}/restore",
    params(("id" = Uuid, Path, description = "id")),
    request_body = HideCommentRequest,
    responses((status = 204, description = "Restored"))
)]
pub async fn restore_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<Uuid>,
    Json(request): Json<HideCommentRequest>,
) -> Response {
    let reason = request.reason;
    by_route(&state, &request_id, person.ctx, id, Action::Restore, reason).await
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(hide_comment, restore_comment),
    components(schemas(HideCommentRequest, HideReason))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/comments/{id}/hide", post(hide_comment))
        .route("/comments/{id}/restore", post(restore_comment))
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
        t.documented("POST", "/api/v1/comments/{id}/hide");
        t.documented("POST", "/api/v1/comments/{id}/restore");
    }
}
