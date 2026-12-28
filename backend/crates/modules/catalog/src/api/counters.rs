//! Catalog counter facades (CN-02 declared, CM-02 and stats build).
//!
//! The counters live in `catalog.story_counters`; other modules change
//! them only through here, in batches, never from a reader's request.

use kernel::{AppError, StoryId, Timestamp, UserId};
use sqlx::PgConnection;

/// How the counters of one story change. Every field is a delta; the
/// decayed hot sums are kept by the implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoryCounterDelta {
    pub story_id: StoryId,
    pub total_reads: i64,
    pub follower_count: i64,
    pub comment_count: i64,
    pub rating_count: i64,
    pub rating_sum: i64,
    pub rating_sq_sum: i64,
}

/// What a ranking needs of one visible story.
#[derive(Debug, Clone, PartialEq)]
pub struct HotInput {
    pub story_id: StoryId,
    pub total_reads: i64,
    pub follower_count: i64,
    pub comment_count: i64,
    pub rating_count: i64,
    pub rating_sum: i64,
    pub published_chapter_count: u32,
    pub last_chapter_at: Option<Timestamp>,
    pub hot_l_reads: f64,
    pub hot_l_follows: f64,
    pub hot_l_comments: f64,
    pub hot_l_ratings: f64,
    pub hot_l_chapters: f64,
}

/// Declared in CN-02; a later module builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn apply_counter_deltas(
    _conn: &mut PgConnection,
    _deltas: &[StoryCounterDelta],
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("catalog.counters"))).await
}

/// Declared in CN-02; a later module builds it. Visible stories only.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn hot_inputs(_conn: &mut PgConnection) -> Result<Vec<HotInput>, AppError> {
    std::future::ready(Err(platform::not_built("catalog.counters"))).await
}

/// Declared in CN-02; CM-02 builds it. The only writer of
/// `author_profiles.follower_count`.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn change_author_followers(
    _conn: &mut PgConnection,
    _deltas: &[(UserId, i32)],
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("catalog.counters"))).await
}
