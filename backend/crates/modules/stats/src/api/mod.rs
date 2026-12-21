//! Public facade for `stats` (M0-12 verify stub, DO NOT MERGE).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kernel::{AppError, ChapterId, StoryId, Timestamp};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{Db, ModuleDef, with_tx};
use sqlx::{PgConnection, Row};
use time::{Date, Month};
use uuid::Uuid;

pub const MAX_PENDING_ENTRIES: usize = 200_000;
const FLUSH_CHUNK_SIZE: usize = 5_000;
const REF_CHUNK_SIZE: usize = 500;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlushReport {
    pub received: usize,
    pub new_reads: usize,
    pub dropped_unknown: usize,
    pub duration: Duration,
}

pub fn vietnam_day(at: Timestamp) -> Date {
    (at.as_offset() + time::Duration::hours(7)).date()
}

pub struct Aggregator {
    max_entries: usize,
    seen: Mutex<HashSet<(Date, ViewerKey, ChapterId)>>,
}

impl Default for Aggregator {
    fn default() -> Self {
        Self::new()
    }
}

impl Aggregator {
    pub fn new() -> Self {
        Self::with_capacity(MAX_PENDING_ENTRIES)
    }

    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            max_entries,
            seen: Mutex::new(HashSet::new()),
        }
    }

    pub fn ingest(&self, beacon: ReadBeacon) -> IngestOutcome {
        let key = (vietnam_day(beacon.at), beacon.viewer, beacon.chapter_id);
        let mut guard = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= self.max_entries {
            return if guard.contains(&key) {
                IngestOutcome::Duplicate
            } else {
                IngestOutcome::FlushNeeded
            };
        }
        if guard.insert(key) {
            IngestOutcome::Accepted
        } else {
            IngestOutcome::Duplicate
        }
    }

    pub fn take(&self) -> Vec<(Date, ViewerKey, ChapterId)> {
        let mut guard = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let drained = std::mem::take(&mut *guard);
        drained.into_iter().collect()
    }

    pub fn len(&self) -> usize {
        let guard = self
            .seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn parse_date_iso(s: &str) -> Option<Date> {
    let mut parts = s.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u8 = parts.next()?.parse().ok()?;
    let d: u8 = parts.next()?.parse().ok()?;
    Date::from_calendar_date(y, Month::try_from(m).ok()?, d).ok()
}

fn format_date_iso(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

fn format_partition_name(d: Date) -> String {
    format!(
        "read_dedupe_{:04}_{:02}_{:02}",
        d.year(),
        u8::from(d.month()),
        d.day()
    )
}

async fn apply_daily_deltas(
    conn: &mut PgConnection,
    chapter_deltas: &BTreeMap<(ChapterId, Date), i32>,
    story_deltas: &BTreeMap<(StoryId, Date), i32>,
) -> Result<(), AppError> {
    if !chapter_deltas.is_empty() {
        let ch_ids: Vec<Uuid> = chapter_deltas
            .keys()
            .map(|(cid, _)| cid.as_uuid())
            .collect();
        let ch_days: Vec<Date> = chapter_deltas.keys().map(|(_, d)| *d).collect();
        let ch_reads: Vec<i32> = chapter_deltas.values().copied().collect();
        sqlx::query(
            "insert into stats.chapter_stats_daily (chapter_id, day, reads) \
             select * from unnest($1::uuid[], $2::date[], $3::int[]) \
             on conflict (chapter_id, day) do update \
             set reads = stats.chapter_stats_daily.reads + excluded.reads",
        )
        .bind(&ch_ids)
        .bind(&ch_days)
        .bind(&ch_reads)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    }

    if !story_deltas.is_empty() {
        let st_ids: Vec<Uuid> = story_deltas.keys().map(|(sid, _)| sid.as_uuid()).collect();
        let st_days: Vec<Date> = story_deltas.keys().map(|(_, d)| *d).collect();
        let st_reads: Vec<i32> = story_deltas.values().copied().collect();
        sqlx::query(
            "insert into stats.story_stats_daily (story_id, day, reads) \
             select * from unnest($1::uuid[], $2::date[], $3::int[]) \
             on conflict (story_id, day) do update \
             set reads = stats.story_stats_daily.reads + excluded.reads",
        )
        .bind(&st_ids)
        .bind(&st_days)
        .bind(&st_reads)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

pub async fn flush(
    db: &Db,
    batch: Vec<(Date, ViewerKey, ChapterId)>,
) -> Result<FlushReport, AppError> {
    let started = Instant::now();
    let received = batch.len();
    if received == 0 {
        return Ok(FlushReport {
            received: 0,
            new_reads: 0,
            dropped_unknown: 0,
            duration: started.elapsed(),
        });
    }

    let report = with_tx(db, |conn| {
        Box::pin(async move {
            let distinct: Vec<ChapterId> = batch
                .iter()
                .map(|&(_, _, cid)| cid)
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let mut visible_story: HashMap<ChapterId, StoryId> = HashMap::new();
            for chunk in distinct.chunks(REF_CHUNK_SIZE) {
                let refs = catalog::api::chapter_refs(conn, chunk).await?;
                for r in refs {
                    if r.visible {
                        visible_story.insert(r.id, r.story_id);
                    }
                }
            }

            let mut valid = Vec::with_capacity(received);
            let mut dropped_unknown = 0usize;
            for item in batch {
                if visible_story.contains_key(&item.2) {
                    valid.push(item);
                } else {
                    dropped_unknown += 1;
                }
            }

            let mut chapter_deltas: BTreeMap<(ChapterId, Date), i32> = BTreeMap::new();
            let mut story_deltas: BTreeMap<(StoryId, Date), i32> = BTreeMap::new();
            let mut new_reads = 0usize;

            for chunk in valid.chunks(FLUSH_CHUNK_SIZE) {
                let days: Vec<Date> = chunk.iter().map(|&(d, _, _)| d).collect();
                let keys: Vec<Vec<u8>> = chunk.iter().map(|&(_, v, _)| v.0.to_vec()).collect();
                let cids: Vec<Uuid> = chunk.iter().map(|&(_, _, c)| c.as_uuid()).collect();
                let inserted = sqlx::query(
                    "insert into stats.read_dedupe (day, viewer_key, chapter_id) \
                     select * from unnest($1::date[], $2::bytea[], $3::uuid[]) \
                     on conflict (day, viewer_key, chapter_id) do nothing \
                     returning day, chapter_id",
                )
                .bind(&days)
                .bind(&keys)
                .bind(&cids)
                .fetch_all(&mut *conn)
                .await
                .map_err(db_err)?;

                new_reads += inserted.len();
                for row in inserted {
                    let day: Date = row.try_get("day").map_err(db_err)?;
                    let cid: ChapterId = row.try_get("chapter_id").map_err(db_err)?;
                    *chapter_deltas.entry((cid, day)).or_default() += 1;
                    let sid = visible_story[&cid];
                    *story_deltas.entry((sid, day)).or_default() += 1;
                }
            }

            apply_daily_deltas(conn, &chapter_deltas, &story_deltas).await?;

            Ok(FlushReport {
                received,
                new_reads,
                dropped_unknown,
                duration: started.elapsed(),
            })
        })
    })
    .await?;

    Ok(report)
}

pub async fn ensure_partitions(db: &Db, today: Date) -> Result<(), AppError> {
    let mut conn = db.pool().acquire().await.map_err(db_err)?;
    let cutoff = today - time::Duration::days(2);

    // Create partitions for today, tomorrow, and the day after.
    let mut day = today;
    for _ in 0..3 {
        let next = day
            .next_day()
            .ok_or_else(|| AppError::internal(anyhow::anyhow!("date overflow")))?;
        let name = format_partition_name(day);
        let from = format_date_iso(day);
        let to = format_date_iso(next);
        let ddl = format!(
            "create table if not exists stats.{name} partition of stats.read_dedupe \
             for values from ('{from}') to ('{to}')"
        );
        sqlx::query(&ddl)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        day = next;
    }

    // Drop any child partition whose upper bound is <= today - 2 days.
    let existing = sqlx::query(
        "select c.relname as name, pg_get_expr(c.relpartbound, c.oid) as bound \
         from pg_inherits i \
         join pg_class c on c.oid = i.inhrelid \
         join pg_class p on p.oid = i.inhparent \
         join pg_namespace n on n.oid = p.relnamespace \
         where n.nspname = 'stats' and p.relname = 'read_dedupe'",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;

    for row in existing {
        let name: String = row.try_get("name").map_err(db_err)?;
        let bound: String = row.try_get("bound").map_err(db_err)?;
        let quoted: Vec<&str> = bound.split('\'').collect();
        if let Some(upper) = quoted.get(3).and_then(|s| parse_date_iso(s))
            && upper <= cutoff
        {
            let escaped = name.replace('"', "\"\"");
            let ddl = format!("drop table if exists stats.\"{escaped}\"");
            sqlx::query(&ddl)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
        }
    }

    Ok(())
}

fn partition_job_handler(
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

fn identity_routes(router: axum::Router<platform::AppState>) -> axum::Router<platform::AppState> {
    router
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "stats.partition",
    handler: partition_job_handler,
    timeout: Duration::from_secs(60),
}];

const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: "stats.partition",
    every: None,
    cron_utc: Some("5 17 * * *"),
}];

pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "stats",
        routes: identity_routes,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &[],
    }
}
