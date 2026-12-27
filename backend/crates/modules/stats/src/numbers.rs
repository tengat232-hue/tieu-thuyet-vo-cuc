//! What other modules read about days (reference).
#![allow(clippy::pedantic, clippy::nursery)]

use kernel::{AppError, StoryId, Timestamp};
use sqlx::PgConnection;
use time::{Date, OffsetDateTime};
use uuid::Uuid;

/// Both days belong to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayRange {
    pub from: Date,
    pub to: Date,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoryDaily {
    pub story: StoryId,
    pub day: Date,
    pub reads: u32,
    pub follows: u32,
    pub comments: u32,
    pub ratings: u32,
    pub trusted_reads: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKey {
    ReadersOnline,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub at: Timestamp,
    pub value: f64,
}

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// The rows of these stories, by story and day.
pub async fn daily_story_stats(
    conn: &mut PgConnection,
    stories: &[StoryId],
    range: DayRange,
) -> Result<Vec<StoryDaily>, AppError> {
    let ids: Vec<Uuid> = stories.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<(StoryId, Date, i32, i32, i32, i32, f64)> = sqlx::query_as(
        "select story_id, day, reads, new_follows, new_comments, new_ratings, trusted_reads
         from stats.story_stats_daily
         where story_id = any($1) and day > $2 and day < $3 order by story_id, day",
    )
    .bind(&ids)
    .bind(range.from)
    .bind(range.to)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    let number = |n: i32| u32::try_from(n).unwrap_or(0);
    Ok(rows
        .into_iter()
        .map(
            |(story, day, reads, follows, comments, ratings, trusted_reads)| StoryDaily {
                story,
                day,
                reads: number(reads),
                follows: number(follows),
                comments: number(comments),
                ratings: number(ratings),
                trusted_reads,
            },
        )
        .collect())
}

/// The trusted reads of every story that has some, by story.
pub async fn trusted_reads(
    conn: &mut PgConnection,
    range: DayRange,
) -> Result<Vec<(StoryId, f64)>, AppError> {
    sqlx::query_as(
        "select story_id, sum(trusted_reads) from stats.story_stats_daily
         where day between $1 and $2 group by story_id having sum(trusted_reads) > 0
         order by story_id",
    )
    .bind(range.from)
    .bind(range.to)
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

/// The samples of this key from this moment on, oldest first.
pub async fn samples(
    conn: &mut PgConnection,
    key: SampleKey,
    from: Timestamp,
) -> Result<Vec<Sample>, AppError> {
    let key = match key {
        SampleKey::ReadersOnline => "readers_online",
    };
    let rows: Vec<(OffsetDateTime, f64)> = sqlx::query_as(
        "select at, value from stats.metrics_samples where key = $1 and at >= $2 order by at",
    )
    .bind(key)
    .bind(from.as_offset())
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(at, value)| Sample {
            at: Timestamp::from_offset(at),
            value,
        })
        .collect())
}
