//! Catalog review and visibility commands (CN-02 declared, CT-04 and
//! moderation build). Commands take the caller's context; facade commands
//! do not write audit entries. The entry use case that handles the request
//! (MO-01 for these commands) writes the audit entry in the same
//! transaction.

use kernel::{AppError, ChapterId, Ctx, StoryId};
use sqlx::PgConnection;

/// A piece of catalog content a command acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentRef {
    Story(StoryId),
    Chapter(ChapterId),
}

/// Declared in CN-02; a later module builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn approve_story(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _id: StoryId,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("catalog.review"))).await
}

/// Declared in CN-02; a later module builds it. `reason` is the text the
/// author reads.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn reject_story(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _id: StoryId,
    _reason: &str,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("catalog.review"))).await
}

/// Hide a story or a chapter (CT-04). Hiding what is hidden changes
/// nothing; `deleted` is refused. The routes of MO-01 check who may hide.
///
/// # Errors
/// 404 when the target does not exist, 409 `story.invalid_transition` for
/// `deleted`, or an internal error.
pub async fn hide(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
    reason: &str,
) -> Result<(), AppError> {
    crate::parts::visibility::hide(conn, ctx, target, reason).await
}

/// Restore a hidden story or chapter to exactly the state before hiding
/// (CT-04). After a takedown only the capability `content.takedown` may.
///
/// # Errors
/// 404 when the target does not exist, 409 `story.invalid_transition` when
/// it is not hidden, 403 `auth.forbidden` after a takedown without the
/// capability, or an internal error.
pub async fn restore(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
) -> Result<(), AppError> {
    crate::parts::visibility::restore(conn, ctx, target).await
}

/// Take a story or a chapter down (CT-04): only the capability
/// `content.takedown` may, and only it may restore afterwards. A takedown
/// blocks the picture for every story that uses it, so it answers the
/// other stories that lost their cover now, for MO-01 to tell their
/// authors.
///
/// # Errors
/// 403 `auth.forbidden` without the capability, 404 when the target does
/// not exist, 409 `story.invalid_transition` for `deleted`, or an
/// internal error.
pub async fn takedown(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
    legal_reason: &str,
) -> Result<Vec<StoryId>, AppError> {
    crate::parts::visibility::takedown(conn, ctx, target, legal_reason).await
}
