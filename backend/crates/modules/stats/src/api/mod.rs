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

pub use kernel::vietnam_day;

pub use crate::app::viewer::viewer_key;
pub use crate::numbers::{
    DayRange, Sample, SampleKey, StoryDaily, daily_story_stats, samples, trusted_reads,
};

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
    sqlx::query("select stats.ensure_read_partitions($1)")
        .bind(today)
        .execute(db.pool())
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
            .map_err(|e| JobError::Retry(anyhow::anyhow!("{e}")))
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

/// One definition per part; the contract modules create the parts.
pub const PARTS: &[ModuleDef] = &[crate::declared::declared()];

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
