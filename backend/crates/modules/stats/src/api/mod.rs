//! Stats facade: aggregator, flush, partitions (ADR-011).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kernel::{AppError, ChapterId, StoryId, Timestamp};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{BackgroundDef, Db, ModuleDef};
use time::Date;
use uuid::Uuid;

pub use crate::app::viewer::viewer_key;

pub mod dto;

pub const MAX_PENDING_ENTRIES: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewerKey(pub [u8; 16]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadBeacon {
    pub chapter_id: ChapterId,
    pub viewer: ViewerKey,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestOutcome {
    Accepted,
    Duplicate,
    FlushNeeded,
}

/// The Vietnam day, from the one function in `kernel` (CN-03).
pub use kernel::vietnam_day;

pub struct Aggregator {
    entries: Mutex<HashSet<(Date, ViewerKey, ChapterId)>>,
    cap: usize,
}

impl Default for Aggregator {
    fn default() -> Self {
        Self::new()
    }
}

impl Aggregator {
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(MAX_PENDING_ENTRIES)
    }

    #[must_use]
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            entries: Mutex::new(HashSet::new()),
            cap: max_entries,
        }
    }

    pub fn ingest(&self, beacon: ReadBeacon) -> IngestOutcome {
        let key = (vietnam_day(beacon.at), beacon.viewer, beacon.chapter_id);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.contains(&key) {
            return IngestOutcome::Duplicate;
        }
        if entries.len() >= self.cap {
            return IngestOutcome::FlushNeeded;
        }
        entries.insert(key);
        IngestOutcome::Accepted
    }

    pub fn take(&self) -> Vec<(Date, ViewerKey, ChapterId)> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        entries.drain().collect()
    }

    /// Puts the reads of a failed flush back and returns how many did not fit.
    pub(crate) fn put_back(&self, reads: Vec<(Date, ViewerKey, ChapterId)>) -> usize {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut lost = 0;
        for read in reads {
            if entries.len() < self.cap {
                entries.insert(read);
            } else if !entries.contains(&read) {
                lost += 1;
            }
        }
        lost
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlushReport {
    pub received: usize,
    pub new_reads: usize,
    pub dropped_unknown: usize,
    pub duration: Duration,
}

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

pub async fn flush(
    db: &Db,
    mut batch: Vec<(Date, ViewerKey, ChapterId)>,
) -> Result<FlushReport, AppError> {
    let started = Instant::now();
    let received = batch.len();
    // One lock order for concurrent flushes (ALGORITHMS §5): sort the whole batch by
    // (day, viewer, chapter) before it is split into chunks, and keep the counts in
    // ordered maps, so that every statement writes its rows in key order.
    batch.sort_unstable();
    let (new_reads, dropped_unknown) = platform::with_tx(db, |conn| {
        Box::pin(async move {
            // Resolve chapters through the catalog facade, chunked.
            let mut distinct: Vec<ChapterId> = batch.iter().map(|(_, _, c)| *c).collect();
            distinct.sort();
            distinct.dedup();
            let mut visible: HashMap<ChapterId, StoryId> = HashMap::new();
            for chunk in distinct.chunks(500) {
                for r in catalog::api::chapter_refs(conn, chunk).await? {
                    if r.visible {
                        visible.insert(r.id, r.story_id);
                    }
                }
            }
            let kept: Vec<(Date, ViewerKey, ChapterId)> = batch
                .iter()
                .copied()
                .filter(|(_, _, c)| visible.contains_key(c))
                .collect();
            let dropped = received - kept.len();

            let mut inserted: Vec<(Uuid, Date)> = Vec::new();
            for chunk in kept.chunks(5_000) {
                let days: Vec<Date> = chunk.iter().map(|(d, _, _)| *d).collect();
                let viewers: Vec<Vec<u8>> = chunk.iter().map(|(_, v, _)| v.0.to_vec()).collect();
                let chapters: Vec<Uuid> = chunk.iter().map(|(_, _, c)| c.as_uuid()).collect();
                let rows: Vec<(Uuid, Date)> = sqlx::query_as(
                    "insert into stats.read_dedupe (day, viewer_key, chapter_id) \
                     select * from unnest($1::date[], $2::bytea[], $3::uuid[]) \
                     on conflict do nothing returning chapter_id, day",
                )
                .bind(&days)
                .bind(&viewers)
                .bind(&chapters)
                .fetch_all(&mut *conn)
                .await
                .map_err(db_err)?;
                inserted.extend(rows);
            }

            let mut chapter_counts: BTreeMap<(Uuid, Date), i32> = BTreeMap::new();
            let mut story_counts: BTreeMap<(Uuid, Date), i32> = BTreeMap::new();
            for (chapter, day) in &inserted {
                *chapter_counts.entry((*chapter, *day)).or_default() += 1;
                if let Some(story) = visible.get(&ChapterId::from_uuid(*chapter)) {
                    *story_counts.entry((story.as_uuid(), *day)).or_default() += 1;
                }
            }
            if !chapter_counts.is_empty() {
                let ids: Vec<Uuid> = chapter_counts.keys().map(|(id, _)| *id).collect();
                let days: Vec<Date> = chapter_counts.keys().map(|(_, d)| *d).collect();
                let reads: Vec<i32> = chapter_counts.values().copied().collect();
                sqlx::query(
                    "insert into stats.chapter_stats_daily (chapter_id, day, reads) \
                     select * from unnest($1::uuid[], $2::date[], $3::int[]) \
                     on conflict (chapter_id, day) do update \
                     set reads = stats.chapter_stats_daily.reads + excluded.reads",
                )
                .bind(&ids)
                .bind(&days)
                .bind(&reads)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
            }
            if !story_counts.is_empty() {
                let ids: Vec<Uuid> = story_counts.keys().map(|(id, _)| *id).collect();
                let days: Vec<Date> = story_counts.keys().map(|(_, d)| *d).collect();
                let reads: Vec<i32> = story_counts.values().copied().collect();
                sqlx::query(
                    "insert into stats.story_stats_daily (story_id, day, reads) \
                     select * from unnest($1::uuid[], $2::date[], $3::int[]) \
                     on conflict (story_id, day) do update \
                     set reads = stats.story_stats_daily.reads + excluded.reads",
                )
                .bind(&ids)
                .bind(&days)
                .bind(&reads)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
            }
            Ok((inserted.len(), dropped))
        })
    })
    .await?;
    Ok(FlushReport {
        received,
        new_reads,
        dropped_unknown,
        duration: started.elapsed(),
    })
}

/// Creates the read partitions of `today` and the next two days and drops the expired
/// ones. A database function does the work: the application role has no DDL rights.
pub async fn ensure_partitions(db: &Db, today: Date) -> Result<(), AppError> {
    let mut conn = db.acquire().await?;
    sqlx::query("select stats.ensure_read_partitions($1)")
        .bind(today)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

fn partition_handler(
    ctx: JobContext,
    _payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let today = vietnam_day(ctx.clock.now());
        ensure_partitions(&ctx.db, today)
            .await
            .map_err(JobError::from)
    })
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "stats.partition",
    handler: partition_handler,
    timeout: Duration::from_secs(60),
}];

const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: "stats.partition",
    every: None,
    cron_utc: Some("5 17 * * *"),
}];

const BACKGROUND: &[BackgroundDef] = &[BackgroundDef {
    name: "stats.flush",
    run: crate::runtime::run,
}];

/// A range of Vietnam days; both days belong to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayRange {
    pub from: Date,
    pub to: Date,
}

/// The numbers of one story on one day.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoryDaily {
    pub story: StoryId,
    pub day: Date,
    pub reads: u32,
    pub follows: u32,
    pub comments: u32,
    pub ratings: u32,
    pub trusted_reads: f64,
}

/// A sampled number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKey {
    ReadersOnline,
}

impl SampleKey {
    fn stored(self) -> &'static str {
        match self {
            Self::ReadersOnline => "readers_online",
        }
    }
}

/// One sample of a number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub at: Timestamp,
    pub value: f64,
}

/// One chapter of the reader heat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChapterHeat {
    pub number: u32,
    pub reads: u32,
    pub rereads: u32,
}

/// Which test of unusual traffic a story failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnusualTest {
    Burst,
    Diversity,
    Jump,
}

/// A story with unusual traffic on a day.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unusual {
    pub story: StoryId,
    pub day: Date,
    pub test: UnusualTest,
    pub reads: u32,
    pub ratio: Option<f64>,
}

/// Readers online now. It cannot answer an error: 0 until ST-02 fills it.
#[must_use]
pub fn readers_online() -> u32 {
    0
}

/// Reads of the Vietnam day. It cannot answer an error: 0 until ST-02
/// fills it.
#[must_use]
pub fn reads_today() -> u64 {
    0
}

/// The daily numbers of these stories in the range, sorted by story and
/// day; days without a row are left out.
///
/// # Errors
/// A database error.
pub async fn daily_story_stats(
    conn: &mut sqlx::PgConnection,
    stories: &[StoryId],
    range: DayRange,
) -> Result<Vec<StoryDaily>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        story_id: Uuid,
        day: Date,
        reads: i32,
        new_follows: i32,
        new_comments: i32,
        new_ratings: i32,
        trusted_reads: f64,
    }
    let ids: Vec<Uuid> = stories.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(
        "select story_id, day, reads, new_follows, new_comments, new_ratings, \
                trusted_reads \
         from stats.story_stats_daily \
         where story_id = any($1) and day >= $2 and day <= $3 \
         order by story_id, day",
    )
    .bind(&ids)
    .bind(range.from)
    .bind(range.to)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let count = |n: i32| u32::try_from(n).unwrap_or(0);
    Ok(rows
        .into_iter()
        .map(|row| StoryDaily {
            story: StoryId::from_uuid(row.story_id),
            day: row.day,
            reads: count(row.reads),
            follows: count(row.new_follows),
            comments: count(row.new_comments),
            ratings: count(row.new_ratings),
            trusted_reads: row.trusted_reads,
        })
        .collect())
}

/// The trusted reads of every story in the range, sorted by story; sums
/// of 0 are left out.
///
/// # Errors
/// A database error.
pub async fn trusted_reads(
    conn: &mut sqlx::PgConnection,
    range: DayRange,
) -> Result<Vec<(StoryId, f64)>, AppError> {
    let rows: Vec<(Uuid, f64)> = sqlx::query_as(
        "select story_id, sum(trusted_reads)::float8 from stats.story_stats_daily \
         where day >= $1 and day <= $2 \
         group by story_id having sum(trusted_reads) > 0 order by story_id",
    )
    .bind(range.from)
    .bind(range.to)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|(story, sum)| (StoryId::from_uuid(story), sum))
        .collect())
}

/// The samples of one key from `from` on, oldest first.
///
/// # Errors
/// A database error.
pub async fn samples(
    conn: &mut sqlx::PgConnection,
    key: SampleKey,
    from: Timestamp,
) -> Result<Vec<Sample>, AppError> {
    let rows: Vec<(time::OffsetDateTime, f64)> = sqlx::query_as(
        "select at, value from stats.metrics_samples \
         where key = $1 and at >= $2 order by at",
    )
    .bind(key.stored())
    .bind(from.as_offset())
    .fetch_all(&mut *conn)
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

/// Declared in CN-03; ST-02 builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn chapter_heat(
    _conn: &mut sqlx::PgConnection,
    _story: StoryId,
) -> Result<Vec<ChapterHeat>, AppError> {
    std::future::ready(Err(platform::not_built("stats.studio_stats"))).await
}

/// Declared in CN-03; ST-01 builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn unusual(_conn: &mut sqlx::PgConnection, _day: Date) -> Result<Vec<Unusual>, AppError> {
    std::future::ready(Err(platform::not_built("stats.anomaly"))).await
}

/// One definition per part (CN-03). The built route `POST /reads` stands
/// in `module()` below, where it has always stood.
pub const PARTS: &[ModuleDef] = &[
    crate::parts::trusted::def(),
    crate::parts::votes::def(),
    crate::parts::presence::def(),
    crate::parts::studio_stats::def(),
    crate::parts::anomaly::def(),
];

#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "stats",
        routes: crate::http::routes,
        openapi: crate::http::reads::openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &["stats.bad_beacon", "stats.bad_origin"],
        background: BACKGROUND,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    /// Declared in CN-03, built by ST-01 and ST-02: the facades answer
    /// `server.not_built`, and the two counters that cannot answer an
    /// error answer 0.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_facades_answer_not_built() {
        let t = platform::testing::TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        let err = chapter_heat(&mut conn, StoryId::new())
            .await
            .expect_err("not built yet");
        assert_eq!((err.status, err.code), (501, "server.not_built"));
        let err = unusual(&mut conn, date!(2027 - 01 - 15))
            .await
            .expect_err("not built yet");
        assert_eq!((err.status, err.code), (501, "server.not_built"));
        assert_eq!(readers_online(), 0);
        assert_eq!(reads_today(), 0);
    }

    #[test]
    fn put_back_keeps_the_cap_and_counts_what_is_lost() {
        let aggregator = Aggregator::with_capacity(3);
        let at = Timestamp::from_offset(time::macros::datetime!(2026-12-20 01:00 UTC));
        let day = date!(2026 - 12 - 20);
        let read = |viewer: u8| {
            (
                day,
                ViewerKey([viewer; 16]),
                ChapterId::from_uuid(Uuid::nil()),
            )
        };
        let beacon = |viewer: u8| ReadBeacon {
            chapter_id: ChapterId::from_uuid(Uuid::nil()),
            viewer: ViewerKey([viewer; 16]),
            at,
        };
        aggregator.ingest(beacon(1));

        assert_eq!(aggregator.put_back(vec![read(1), read(2)]), 0);
        assert_eq!(aggregator.len(), 2, "a read that came again counts once");
        assert_eq!(aggregator.put_back(vec![read(3), read(4), read(5)]), 2);
        assert_eq!(aggregator.len(), 3);
        assert_eq!(aggregator.put_back(vec![read(1), read(2), read(6)]), 1);

        let mut kept = aggregator.take();
        kept.sort_unstable();
        assert_eq!(kept, vec![read(1), read(2), read(3)]);
    }
}
