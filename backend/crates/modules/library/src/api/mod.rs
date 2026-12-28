//! Library facades (CN-02 declared, LB-01 builds). Routes live in the
//! parts; what belongs to no part is the handler that removes a deleted
//! user's rows.

use kernel::{AppError, ParagraphId, StoryId, UserId};
use platform::ModuleDef;
use sqlx::PgConnection;

pub mod dto;

/// One chapter a reader has read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadMark {
    pub user: UserId,
    pub story: StoryId,
    pub chapter_number: u32,
}

/// What the library knows of one story for one reader: the shelf flags,
/// the progress and the read bitmap (bit `n` = chapter `n` read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryState {
    pub in_reading: bool,
    pub is_favorite: bool,
    pub chapter_number: Option<u32>,
    pub paragraph_id: Option<ParagraphId>,
    pub read_bitmap: Vec<u8>,
}

/// Declared in CN-02; LB-01 builds it. Answers, per mark, whether the
/// chapter had been read before.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn mark_read(
    _conn: &mut PgConnection,
    _batch: &[ReadMark],
) -> Result<Vec<bool>, AppError> {
    std::future::ready(Err(platform::not_built("library.progress"))).await
}

/// Declared in CN-02; LB-01 builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn story_state(
    _conn: &mut PgConnection,
    _user: UserId,
    _story: StoryId,
) -> Result<StoryState, AppError> {
    std::future::ready(Err(platform::not_built("library.shelf"))).await
}

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// One definition per part (CN-02).
pub const PARTS: &[ModuleDef] = &[
    crate::parts::progress::def(),
    crate::parts::shelf::def(),
    crate::parts::bookmarks::def(),
];

/// What belongs to no part: removing a deleted user's rows.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "library",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: crate::jobs::JOBS,
        subscriptions: crate::jobs::SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use platform::testing::TestDb;

    use super::*;

    /// Declared in CN-02, built by LB-01: the facades answer
    /// `server.not_built`, never a made-up value.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_facades_answer_not_built() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        let err = mark_read(&mut conn, &[]).await.expect_err("not built yet");
        assert_eq!((err.status, err.code), (501, "server.not_built"));
        let err = story_state(&mut conn, UserId::new(), StoryId::new())
            .await
            .expect_err("not built yet");
        assert_eq!((err.status, err.code), (501, "server.not_built"));
    }
}
