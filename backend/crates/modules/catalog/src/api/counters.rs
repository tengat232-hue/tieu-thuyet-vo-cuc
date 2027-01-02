//! Catalog counter facades (CN-02 declared, CM-02 built).
//!
//! The counters live in `catalog.story_counters`; other modules change
//! them only through here, in batches, never from a reader's request.

use std::collections::BTreeMap;

use kernel::{AppError, StoryId, Timestamp, UserId};
use sqlx::PgConnection;
use time::OffsetDateTime;
use time::macros::datetime;
use uuid::Uuid;

use super::db_err;

/// The zero of the hot sums (ALGORITHMS-MATH section 3). It never changes.
pub const HOT_EPOCH: Timestamp = Timestamp::from_offset(datetime!(2026-01-01 00:00 UTC));
const HALF_LIFE_SECONDS: f64 = 43_200.0;

/// How the counters of one story change. Every count is a delta; a hot
/// weight is the plain number of events at `at`, 0 for none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoryCounterDelta {
    pub story_id: StoryId,
    pub at: Timestamp,
    pub total_reads: i64,
    pub follower_count: i64,
    pub comment_count: i64,
    pub rating_count: i64,
    pub rating_sum: i64,
    pub rating_sq_sum: i64,
    pub hot_reads: f64,
    pub hot_follows: f64,
    pub hot_comments: f64,
    pub hot_ratings: f64,
    pub hot_chapters: f64,
}

impl StoryCounterDelta {
    /// No change yet.
    #[must_use]
    pub fn new(story_id: StoryId, at: Timestamp) -> Self {
        Self {
            story_id,
            at,
            total_reads: 0,
            follower_count: 0,
            comment_count: 0,
            rating_count: 0,
            rating_sum: 0,
            rating_sq_sum: 0,
            hot_reads: 0.0,
            hot_follows: 0.0,
            hot_comments: 0.0,
            hot_ratings: 0.0,
            hot_chapters: 0.0,
        }
    }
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

const COUNTERS: [&str; 6] = [
    "total_reads",
    "follower_count",
    "comment_count",
    "rating_count",
    "rating_sum",
    "rating_sq_sum",
];

/// log2(2^a + 2^b). An empty sum is -Infinity and needs its own case.
fn log_add(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY {
        return b;
    }
    if b == f64::NEG_INFINITY {
        return a;
    }
    a.max(b) + (-(a - b).abs()).exp2().ln_1p() / std::f64::consts::LN_2
}

/// Everything that one batch changes about one story.
struct Change {
    counts: [i64; 6],
    sums: [f64; 5],
}

impl Change {
    const NONE: Self = Self {
        counts: [0; 6],
        sums: [f64::NEG_INFINITY; 5],
    };

    fn add(&mut self, delta: &StoryCounterDelta) {
        let counts = [
            delta.total_reads,
            delta.follower_count,
            delta.comment_count,
            delta.rating_count,
            delta.rating_sum,
            delta.rating_sq_sum,
        ];
        for (sum, count) in self.counts.iter_mut().zip(counts) {
            *sum += count;
        }
        let weights = [
            delta.hot_reads,
            delta.hot_follows,
            delta.hot_comments,
            delta.hot_ratings,
            delta.hot_chapters,
        ];
        let age = (delta.at.as_offset() - HOT_EPOCH.as_offset()).as_seconds_f64();
        for (i, (sum, weight)) in self.sums.iter_mut().zip(weights).enumerate() {
            if weight > 0.0 {
                let size = if i == 0 { weight } else { weight.log2() };
                *sum = log_add(*sum, size + age / HALF_LIFE_SECONDS);
            }
        }
    }
}

/// Changes the counters of these stories in the caller's transaction. A
/// counter never falls below 0; if it would, that is logged. Unknown
/// stories are left out. The rows are locked in the order of their ids.
///
/// # Errors
/// A database error.
pub async fn apply_counter_deltas(
    conn: &mut PgConnection,
    deltas: &[StoryCounterDelta],
) -> Result<(), AppError> {
    let mut changes: BTreeMap<Uuid, Change> = BTreeMap::new();
    for delta in deltas {
        changes
            .entry(delta.story_id.as_uuid())
            .or_insert(Change::NONE)
            .add(delta);
    }
    let ids: Vec<Uuid> = changes.keys().copied().collect();
    sqlx::query(
        "insert into catalog.story_counters (story_id) \
         select id from catalog.stories where id = any($1) and review_state = 'approved' order by id \
         on conflict do nothing",
    )
    .bind(&ids)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let rows: Vec<(Uuid, Vec<i64>, Vec<f64>)> = sqlx::query_as(
        "select story_id, \
                array[total_reads, follower_count, comment_count, rating_count, \
                      rating_sum, rating_sq_sum]::bigint[], \
                array[hot_l_reads, hot_l_follows, hot_l_comments, hot_l_ratings, \
                      hot_l_chapters] \
         from catalog.story_counters where story_id = any($1) \
         order by story_id",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;

    let mut stories: Vec<Uuid> = Vec::with_capacity(rows.len());
    let mut counts: [Vec<i64>; 6] = Default::default();
    let mut sums: [Vec<f64>; 5] = Default::default();
    for (story, old_counts, old_sums) in rows {
        let change = changes.get(&story).unwrap_or(&Change::NONE);
        stories.push(story);
        for (i, name) in COUNTERS.into_iter().enumerate() {
            let value = old_counts[i] + change.counts[i];
            if value < 0 {
                tracing::error!(story = %story, counter = name, "it would fall below 0");
            }
            counts[i].push(value.max(0));
        }
        for (i, column) in sums.iter_mut().enumerate() {
            column.push(log_add(old_sums[i], change.sums[i]));
        }
    }
    let mut update = sqlx::query(
        "update catalog.story_counters k set \
             total_reads = n.c1, follower_count = n.c2, comment_count = n.c3, \
             rating_count = n.c4, rating_sum = n.c5, rating_sq_sum = n.c6, \
             hot_l_reads = n.h1, hot_l_follows = n.h2, hot_l_comments = n.h3, \
             hot_l_ratings = n.h4, hot_l_chapters = n.h5 \
         from unnest($1::uuid[], $2::bigint[], $3::bigint[], $4::bigint[], $5::bigint[], \
                     $6::bigint[], $7::bigint[], $8::float8[], $9::float8[], $10::float8[], \
                     $11::float8[], $12::float8[]) \
              as n(id, c1, c2, c3, c4, c5, c6, h1, h2, h3, h4, h5) \
         where k.story_id = n.id",
    )
    .bind(&stories);
    for column in &counts {
        update = update.bind(column);
    }
    for column in &sums {
        update = update.bind(column);
    }
    update.execute(&mut *conn).await.map_err(db_err)?;
    Ok(())
}

/// What the rankings need, of every visible story, sorted by id.
///
/// # Errors
/// A database error.
pub async fn hot_inputs(conn: &mut PgConnection) -> Result<Vec<HotInput>, AppError> {
    type Row = (Uuid, i32, Option<OffsetDateTime>, Vec<i64>, Vec<f64>);
    let rows: Vec<Row> = sqlx::query_as(
        "select s.id, s.published_chapter_count, s.last_chapter_at, \
                array[coalesce(k.total_reads, 0), coalesce(k.follower_count, 0), \
                      coalesce(k.comment_count, 0), coalesce(k.rating_count, 0), \
                      coalesce(k.rating_sum, 0)]::bigint[], \
                array[coalesce(k.hot_l_reads, '-Infinity'), \
                      coalesce(k.hot_l_follows, '-Infinity'), \
                      coalesce(k.hot_l_comments, '-Infinity'), \
                      coalesce(k.hot_l_ratings, '-Infinity'), \
                      coalesce(k.hot_l_chapters, '-Infinity')]::float8[] \
         from catalog.stories s \
         left join catalog.story_counters k on k.story_id = s.id \
         where s.review_state = 'approved' and s.published_chapter_count > 0 \
         order by s.id",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(id, chapters, last, counts, sums)| HotInput {
            story_id: StoryId::from_uuid(id),
            total_reads: counts[0],
            follower_count: counts[1],
            comment_count: counts[2],
            rating_count: counts[3],
            rating_sum: counts[4],
            published_chapter_count: u32::try_from(chapters).unwrap_or(0),
            last_chapter_at: last.map(Timestamp::from_offset),
            hot_l_reads: sums[0],
            hot_l_follows: sums[1],
            hot_l_comments: sums[2],
            hot_l_ratings: sums[3],
            hot_l_chapters: sums[4],
        })
        .collect())
}

/// The only writer of `author_profiles.follower_count`. Works like
/// [`apply_counter_deltas`].
///
/// # Errors
/// A database error.
pub async fn change_author_followers(
    conn: &mut PgConnection,
    deltas: &[(UserId, i32)],
) -> Result<(), AppError> {
    let mut changes: BTreeMap<Uuid, i64> = BTreeMap::new();
    for (author, change) in deltas {
        changes.insert(author.as_uuid(), i64::from(*change));
    }
    let ids: Vec<Uuid> = changes.keys().copied().collect();
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(
        "select user_id, follower_count::bigint from catalog.author_profiles \
         where user_id = any($1) order by user_id for no key update",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut authors: Vec<Uuid> = Vec::with_capacity(rows.len());
    let mut counts: Vec<i64> = Vec::with_capacity(rows.len());
    for (author, old) in rows {
        let value = old + changes.get(&author).copied().unwrap_or(0);
        if value < 0 {
            let counter = "follower_count";
            tracing::error!(author = %author, counter, "it would fall below 0");
        }
        authors.push(author);
        counts.push(value.max(0));
    }
    sqlx::query(
        "update catalog.author_profiles a set follower_count = n.followers \
         from unnest($1::uuid[], $2::bigint[]) as n(id, followers) \
         where a.user_id = n.id",
    )
    .bind(&authors)
    .bind(&counts)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}
