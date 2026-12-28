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

/// Declared in CN-02; a later module builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn hide(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _target: ContentRef,
    _reason: &str,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("catalog.visibility"))).await
}

/// Declared in CN-02; a later module builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn restore(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _target: ContentRef,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("catalog.visibility"))).await
}

/// Declared in CN-02; a later module builds it. A takedown blocks the
/// picture for every story that uses it, so it answers the other stories
/// that lost their cover, for MO-01 to tell their authors.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn takedown(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _target: ContentRef,
    _legal_reason: &str,
) -> Result<Vec<StoryId>, AppError> {
    std::future::ready(Err(platform::not_built("catalog.visibility"))).await
}
