//! Stats facade: aggregator, flush, partitions (ADR-011).

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kernel::{AppError, ChapterId, StoryId, Timestamp};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{Db, ModuleDef};
use time::Date;
use uuid::Uuid;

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

#[must_use]
pub fn vietnam_day(at: Timestamp) -> Date {
    (at.as_offset() + Duration::from_hours(7)).date()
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
    batch: Vec<(Date, ViewerKey, ChapterId)>,
) -> Result<FlushReport, AppError> {
    let started = Instant::now();
    let received = batch.len();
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

            let mut chapter_counts: HashMap<(Uuid, Date), i32> = HashMap::new();
            let mut story_counts: HashMap<(Uuid, Date), i32> = HashMap::new();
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

pub async fn ensure_partitions(db: &Db, today: Date) -> Result<(), AppError> {
    platform::with_tx(db, |conn| {
        Box::pin(async move {
            for offset in 0..=2 {
                let day = today + Duration::from_hours(offset * 24);
                let next = day + Duration::from_hours(24);
                let name = format!(
                    "read_dedupe_{:04}_{:02}_{:02}",
                    day.year(),
                    u8::from(day.month()),
                    day.day()
                );
                sqlx::query(&format!(
                    "create table if not exists stats.{name} partition of stats.read_dedupe \
                     for values from ('{day}') to ('{next}')"
                ))
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
            }
            // Drop partitions whose upper bound is <= today - 2 days.
            let cutoff = today - Duration::from_hours(48);
            let children: Vec<(String, String)> = sqlx::query_as(
                "select c.relname, pg_get_expr(c.relpartbound, c.oid) \
                 from pg_inherits i join pg_class c on c.oid = i.inhrelid \
                 join pg_class p on p.oid = i.inhparent \
                 join pg_namespace n on n.oid = p.relnamespace \
                 where p.relname = 'read_dedupe' and n.nspname = 'stats'",
            )
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
            for (name, bound) in children {
                // bound: FOR VALUES FROM ('2026-12-18') TO ('2026-12-19')
                if let Some(upper) = bound
                    .rsplit("TO ('")
                    .next()
                    .and_then(|s| s.split('\'').next())
                    .and_then(|s| {
                        Date::parse(s, &time::format_description::well_known::Iso8601::DATE).ok()
                    })
                    && upper <= cutoff
                {
                    sqlx::query(&format!("drop table if exists stats.{name}"))
                        .execute(&mut *conn)
                        .await
                        .map_err(db_err)?;
                }
            }
            Ok(())
        })
    })
    .await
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

pub use crate::app::viewer::viewer_key;

#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "stats",
        routes: crate::http::routes,
        openapi: crate::http::openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &["stats.bad_beacon", "stats.bad_origin"],
        background: crate::runtime::BACKGROUND,
    }
}
