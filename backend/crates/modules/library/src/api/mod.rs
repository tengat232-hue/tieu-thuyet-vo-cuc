//! Library facades (CN-02 declared, LB-01 built). Routes live in the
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
/// the progress and the read bitmap (bit `n - 1` = chapter `n` read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryState {
    pub in_reading: bool,
    pub is_favorite: bool,
    pub chapter_number: Option<u32>,
    pub paragraph_id: Option<ParagraphId>,
    pub read_bitmap: Vec<u8>,
}

/// Marks chapters as read and answers for each mark, in the order of the batch, whether
/// the chapter had been read before. It works in the transaction of the caller; of any
/// number of parallel calls exactly one is the first. At most 1,000 marks at once.
///
/// # Errors
/// 422 `library.invalid` for a chapter outside 1 to 20,000, or a database error.
pub async fn mark_read(conn: &mut PgConnection, batch: &[ReadMark]) -> Result<Vec<bool>, AppError> {
    crate::parts::progress::mark_read(conn, batch).await
}

/// What this reader has on this story, in one statement; empty values without data.
///
/// # Errors
/// A database error.
pub async fn story_state(
    conn: &mut PgConnection,
    user: UserId,
    story: StoryId,
) -> Result<StoryState, AppError> {
    type Row = (bool, bool, Option<i32>, Option<String>, Vec<u8>);
    let (in_reading, is_favorite, chapter, paragraph, read_bitmap): Row = sqlx::query_as(
        "select coalesce(e.in_reading, false), coalesce(e.is_favorite, false), \
             p.chapter_number, p.paragraph_id, \
             case when e.user_id is null or r.user_id is null then ''::bytea \
                  else r.read_bitmap end \
         from (select $1::uuid as user_id, $2::uuid as story_id) me \
         left join library.library_entries e using (user_id, story_id) \
         left join library.reading_progress p using (user_id, story_id) \
         left join library.story_reads r using (user_id, story_id)",
    )
    .bind(user.as_uuid())
    .bind(story.as_uuid())
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    Ok(StoryState {
        in_reading,
        is_favorite,
        chapter_number: chapter.and_then(|n| u32::try_from(n).ok()),
        paragraph_id: paragraph.map(ParagraphId::new),
        read_bitmap,
    })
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

    /// Without data the facades answer with empty values.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn facades_answer_a_new_reader() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        let marks = mark_read(&mut conn, &[]).await.expect("no marks");
        assert!(marks.is_empty());
        let state = story_state(&mut conn, UserId::new(), StoryId::new())
            .await
            .expect("a state");
        assert!(state.read_bitmap.is_empty() && state.chapter_number.is_none());
    }
}
