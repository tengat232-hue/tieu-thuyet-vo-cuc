//! Reference for the proof of the CT-01 pack. Never merged.
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use kernel::{AppError, Cursor, StoryId};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{VISIBLE, genres};
use crate::api::{db_err, story_cards};

const JOB: &str = "catalog.refresh_list_order";

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: JOB,
    handler: |context, _| Box::pin(refresh(context)),
    timeout: Duration::from_secs(60),
}];
const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: JOB,
    every: Some(Duration::from_secs(600)),
    cron_utc: None,
}];

pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &["catalog.bad_filter", "story.gone"],
        background: &[],
    }
}

async fn refresh(context: JobContext) -> Result<(), JobError> {
    let (mean, c): (f64, f64) = sqlx::query_as(&format!(
        "with r as (select k.rating_count::float8 as n, k.rating_sum::float8 as t,
                 k.rating_sq_sum::float8 as q
             from catalog.story_counters k join catalog.stories s on s.id = k.story_id
             where k.rating_count > 0 and {VISIBLE}),
         a as (select sum(t) / sum(n) as mean, sum(q - t * t / n) / nullif(sum(n - 1), 0) as w
             from r),
         b as (select count(*) as big, var_samp(t / n) as spread, avg(1 / n) as part
             from r where n >= 5)
         select coalesce(mean, 0), case when big < 2 or w is null or spread <= w * part then 50
             else least(50, greatest(3, w / (spread - w * part))) end::float8 from a, b"
    ))
    .fetch_one(context.db.pool())
    .await
    .map_err(|e| JobError::Permanent(e.into()))?;
    tracing::info!(mean, c, "order of the lists");
    sqlx::query(&format!(
        "update catalog.stories o set order_reads = v.reads, order_rating = v.rating
         from (select s.id, coalesce(k.total_reads, 0) as reads,
                 round(coalesce(k.rating_sum::float8
                     / nullif(k.rating_count, 0), $1 * $2 / $2)::numeric, 9)::float8 as rating
             from catalog.stories s left join catalog.story_counters k on k.story_id = s.id
             where {VISIBLE}) v
         where v.id = o.id and (o.order_reads, o.order_rating) is distinct from (v.reads, v.rating)"
    ))
    .bind(mean)
    .bind(c)
    .execute(context.db.pool())
    .await
    .map_err(|e| JobError::Permanent(e.into()))?;
    Ok(())
}

/// The size of a page; `None` puts the reason into `wrong`.
pub fn limit(
    asked: Option<&String>,
    normal: i64,
    most: i64,
    wrong: &mut BTreeMap<String, &'static str>,
) -> i64 {
    let Some(text) = asked else { return normal };
    let reason = if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        "invalid"
    } else {
        match text.parse::<i64>() {
            Ok(0) => "too_small",
            Ok(number) if number <= most => return number,
            _ => "too_large",
        }
    };
    wrong.insert("limit".to_owned(), reason);
    normal
}

pub fn bad_cursor() -> AppError {
    AppError::invalid("pagination.bad_cursor", BTreeMap::new())
}

#[derive(Serialize, Deserialize)]
struct Place {
    filters: [Option<String>; 5],
    value: String,
    id: Uuid,
}

pub async fn page(state: &AppState, query: &HashMap<String, String>) -> Result<Value, AppError> {
    let mut wrong = BTreeMap::new();
    let sort = query.get("sort").map_or("updated", String::as_str);
    let (column, _) = match sort {
        "updated" => ("s.last_chapter_at", "timestamptz"),
        "new" => ("s.first_published_at", "timestamptz"),
        "reads" => ("s.order_reads", "bigint"),
        "rating" => ("s.order_rating", "float8"),
        _ => {
            wrong.insert("sort".to_owned(), "invalid");
            ("", "")
        }
    };
    let progress = query.get("progress");
    if progress.is_some_and(|p| !["ongoing", "completed", "hiatus"].contains(&p.as_str())) {
        wrong.insert("progress".to_owned(), "invalid");
    }
    let (low, high) = match query.get("length").map(String::as_str) {
        None => (0, i32::MAX),
        Some("short") => (0, 99),
        Some("medium") => (101, 500),
        Some("long") => (501, i32::MAX),
        Some(_) => {
            wrong.insert("length".to_owned(), "invalid");
            (0, 0)
        }
    };
    let limit = limit(query.get("limit"), 20, 50, &mut wrong);
    if !wrong.is_empty() {
        return Err(AppError::invalid("catalog.bad_filter", wrong));
    }
    let filters = [
        Some(sort.to_owned()),
        query.get("genre").cloned(),
        query.get("tag").cloned(),
        progress.cloned(),
        query.get("length").cloned(),
    ];
    let place: Option<Place> = match query.get("cursor") {
        None => None,
        Some(raw) => {
            let place: Place = Cursor::from_raw(raw).decode()?;
            if place.filters != filters {
                return Err(bad_cursor());
            }
            Some(place)
        }
    };

    let nothing = json!({"items": [], "nextCursor": null});
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let mut genre_ids: Option<Vec<i16>> = None;
    if let Some(genre) = query.get("genre") {
        let ids: Vec<i16> = sqlx::query_scalar(
            "select g.id from catalog.genres g left join catalog.genres p on p.id = g.parent_id
             where g.slug = $1 or p.slug = $1",
        )
        .bind(genre)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        if ids.is_empty() {
            return Ok(nothing);
        }
        genre_ids = Some(ids);
    }
    let mut tag_id: Option<i64> = None;
    if let Some(tag) = query.get("tag") {
        if genres::blocked(&mut conn).await?.contains(tag) {
            return Ok(nothing);
        }
        tag_id = sqlx::query_scalar("select id from catalog.tags where slug::text = $1")
            .bind(tag)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
        if tag_id.is_none() {
            return Ok(nothing);
        }
    }

    // The stories of a small genre or tag first, otherwise along the index of the sort.
    let mut few: Option<Vec<Uuid>> = None;
    if genre_ids.is_some() || tag_id.is_some() {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "select l.story_id from unnest($1::smallint[]) g, lateral (select story_id
                 from catalog.story_genres where $2::bigint is null and genre_id = g
                 order by genre_id, story_id limit 2000) l
             union select t.story_id from (select story_id from catalog.story_tags
                 where tag_id = $2 order by tag_id, story_id limit 2000) t limit 2000",
        )
        .bind(genre_ids.clone().unwrap_or_default())
        .bind(tag_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        few = (ids.len() < 2_000).then_some(ids);
    }
    let from = if few.is_some() {
        "unnest($8::uuid[]) i, lateral (select * from catalog.stories s where s.id = i offset 0) s"
    } else {
        "(select $8::uuid[]) i, catalog.stories s"
    };
    let skip: i64 = place.as_ref().map_or(0, |p| p.value.parse().unwrap_or(0));
    let rows: Vec<(Uuid, String)> = sqlx::query_as(&format!(
        "select s.id, {column}::text from {from}
         where {VISIBLE} and {column} is not null
             and ($1::text is null or $2::uuid is not null)
             and ($3::text is null or s.progress = $3::text::catalog.story_progress)
             and s.published_chapter_count between $4 and $5
             and ($6::smallint[] is null or (select true from catalog.story_genres l
                 where l.story_id = s.id and l.genre_id = any($6) limit 1))
             and ($7::bigint is null or (select true from catalog.story_tags l
                 where l.story_id = s.id and l.tag_id = $7 limit 1))
         order by {column} desc, s.id desc limit $9 offset $10"
    ))
    .bind(place.as_ref().map(|p| p.value.clone()))
    .bind(place.as_ref().map(|p| p.id))
    .bind(progress)
    .bind(low)
    .bind(high)
    .bind(genre_ids)
    .bind(tag_id)
    .bind(few)
    .bind(limit + 1)
    .bind(skip)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let shown = &rows[..rows.len().min(limit as usize)];
    let next = (rows.len() > shown.len()).then(|| {
        let id = shown[shown.len() - 1].0;
        let value = (skip + shown.len() as i64).to_string();
        Cursor::encode(&Place { filters, value, id })
    });
    let ids: Vec<StoryId> = shown.iter().map(|row| StoryId::from_uuid(row.0)).collect();
    Ok(json!({"items": story_cards(&mut conn, &ids).await?, "nextCursor": next}))
}
