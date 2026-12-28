//! Catalog review and visibility commands (CN-02 declared, CT-04 and
//! moderation build). Commands take the caller's context; the audit entry
//! is written by the implementation in the same transaction.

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
    Err(platform::not_built("catalog.review"))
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
    Err(platform::not_built("catalog.review"))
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
    Err(platform::not_built("catalog.visibility"))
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
    Err(platform::not_built("catalog.visibility"))
}

/// Declared in CN-02; a later module builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn takedown(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _target: ContentRef,
    _legal_reason: &str,
) -> Result<(), AppError> {
    Err(platform::not_built("catalog.visibility"))
}
