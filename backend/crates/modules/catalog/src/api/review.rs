//! Reference for the proof of the CT-04 pack. Never merged.
#![allow(clippy::missing_errors_doc)]

use kernel::{AppError, ChapterId, Ctx, StoryId};
use sqlx::PgConnection;

use crate::parts::visibility;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentRef {
    Story(StoryId),
    Chapter(ChapterId),
}

pub async fn hide(
    conn: &mut PgConnection,
    _ctx: &Ctx,
    target: ContentRef,
    reason: &str,
) -> Result<(), AppError> {
    visibility::hide(conn, target, reason).await
}

pub async fn restore(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
) -> Result<(), AppError> {
    visibility::restore(conn, ctx, target).await
}

pub async fn takedown(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
    legal_reason: &str,
) -> Result<Vec<StoryId>, AppError> {
    visibility::takedown(conn, ctx, target, legal_reason).await
}
