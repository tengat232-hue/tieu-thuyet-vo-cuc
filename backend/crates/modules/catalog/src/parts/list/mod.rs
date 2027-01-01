//! `list` part: `GET /stories` with filters, sorts and keyset pages (CT-01).

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, RawQuery, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::{AppError, Cursor, RequestId, Timestamp, slugify};
use platform::http::error_response;
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use sqlx::{Acquire, PgConnection, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{AuthorDto, CoverDto, ListedStoryDto, StoryListDto};
use crate::api::public::{
    authors, bad_cursor, bad_filter, covers, filter_hash, limit_value, param, query_params,
};
use crate::api::read::{StoryProgress, db_err};
use crate::parts::genres::{VISIBLE, blocked_slugs};

const CACHE: &str = "public, s-maxage=60, stale-while-revalidate=300";
pub(crate) const REFRESH_JOB: JobHandlerDef = JobHandlerDef {
    kind: "catalog.refresh_list_order",
    handler: refresh_job,
    timeout: Duration::from_secs(120),
};
pub(crate) const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: "catalog.refresh_list_order",
    every: Some(Duration::from_secs(600)),
    cron_utc: None,
}];

#[derive(Serialize, Deserialize)]
struct ListCursor {
    v: String,
    id: Uuid,
    h: u64,
}

/// The sort value of a cursor, already checked: a time cursor holds
/// the moment itself, or `None` for the null sentinel `i64::MIN`.
enum SortValue {
    Time(Option<OffsetDateTime>),
    Reads(i64),
    Rating(u64),
}

struct Ask {
    sort: String,
    genre: Option<String>,
    tag: Option<String>,
    progress: Option<String>,
    length: Option<String>,
    limit: u32,
    cursor: Option<ListCursor>,
    value: Option<SortValue>,
    hash: u64,
}

fn parse(params: &[(String, String)]) -> Result<Ask, AppError> {
    let mut fields: BTreeMap<String, &'static str> = BTreeMap::new();
    let sort = param(params, "sort").unwrap_or("updated").to_owned();
    if !matches!(sort.as_str(), "updated" | "reads" | "rating" | "new") {
        fields.insert("sort".to_owned(), "invalid");
    }
    let progress = param(params, "progress").map(str::to_owned);
    if progress
        .as_deref()
        .is_some_and(|p| !matches!(p, "ongoing" | "completed" | "hiatus"))
    {
        fields.insert("progress".to_owned(), "invalid");
    }
    let length = param(params, "length").map(str::to_owned);
    if length
        .as_deref()
        .is_some_and(|l| !matches!(l, "short" | "medium" | "long"))
    {
        fields.insert("length".to_owned(), "invalid");
    }
    let limit = limit_value(params, 20, 50, &mut fields);
    if !fields.is_empty() {
        return Err(bad_filter(fields));
    }
    let genre = param(params, "genre").map(str::to_owned);
    let tag = param(params, "tag").map(slugify);
    let hash = filter_hash(&[
        Some(sort.as_str()),
        genre.as_deref(),
        tag.as_deref(),
        progress.as_deref(),
        length.as_deref(),
    ]);
    let (cursor, value) = match param(params, "cursor") {
        None => (None, None),
        Some(raw) => {
            let cursor: ListCursor = Cursor::from_raw(raw).decode()?;
            if cursor.h != hash {
                return Err(bad_cursor());
            }
            let value = parse_value(&sort, &cursor.v).ok_or_else(bad_cursor)?;
            (Some(cursor), Some(value))
        }
    };
    Ok(Ask {
        sort,
        genre,
        tag,
        progress,
        length,
        limit: limit.unwrap_or(20),
        cursor,
        value,
        hash,
    })
}

fn parse_value(sort: &str, raw: &str) -> Option<SortValue> {
    match sort {
        "reads" => raw.parse::<i64>().ok().map(SortValue::Reads),
        "rating" => raw.parse::<u64>().ok().map(SortValue::Rating),
        _ => {
            // Microseconds since the epoch; `i64::MIN` alone stands for
            // null. Any other negative or too large a number is a bad
            // cursor (422), never a database error (500).
            let micros = raw.parse::<i64>().ok()?;
            if micros == i64::MIN {
                return Some(SortValue::Time(None));
            }
            if micros < 0 {
                return None;
            }
            OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1_000)
                .ok()
                .map(|at| SortValue::Time(Some(at)))
        }
    }
}

fn sort_expr(sort: &str) -> &'static str {
    match sort {
        "reads" => "s.list_reads",
        "rating" => "s.list_rating",
        "new" => "s.first_published_at",
        _ => "s.last_chapter_at",
    }
}

fn value_expr(sort: &str) -> String {
    match sort {
        "reads" => "s.list_reads::text".to_owned(),
        "rating" => "s.list_rating::text".to_owned(),
        _ => {
            let col = if sort == "new" {
                "s.first_published_at"
            } else {
                "s.last_chapter_at"
            };
            format!(
                "(case when {col} is null then {}                   else (extract(epoch from {col}) * 1000000)::bigint end)::text",
                i64::MIN
            )
        }
    }
}

fn cursor_value(sort: &str, raw: &str) -> String {
    if sort == "rating" {
        raw.parse::<f64>()
            .map(|v| v.to_bits().to_string())
            .unwrap_or_default()
    } else {
        raw.to_owned()
    }
}

#[derive(sqlx::FromRow)]
struct CardRow {
    id: Uuid,
    slug: String,
    title: String,
    author_id: Uuid,
    pen_name: String,
    progress: StoryProgress,
    published_chapter_count: i32,
    last_chapter_at: Option<OffsetDateTime>,
    cover_media_id: Option<Uuid>,
    total_reads: i64,
    rating_count: i32,
    rating_avg: Option<f64>,
    #[sqlx(default)]
    sort_value: String,
}

async fn cards(
    conn: &mut PgConnection,
    rows: Vec<CardRow>,
) -> Result<Vec<ListedStoryDto>, AppError> {
    let author_rows: Vec<(Uuid, String)> = rows
        .iter()
        .map(|r| (r.author_id, r.pen_name.clone()))
        .collect();
    let authors = authors(conn, &author_rows).await?;
    let cover_ids: Vec<Option<Uuid>> = rows.iter().map(|r| r.cover_media_id).collect();
    let covers = covers(conn, &cover_ids).await?;
    Ok(rows
        .into_iter()
        .zip(authors)
        .zip(covers)
        .map(|((r, author), cover)| ListedStoryDto {
            id: r.id,
            slug: r.slug,
            title: r.title,
            author,
            progress: r.progress,
            published_chapter_count: u32::try_from(r.published_chapter_count).unwrap_or(0),
            last_chapter_at: r
                .last_chapter_at
                .map_or_else(Timestamp::now, Timestamp::from_offset),
            cover,
            total_reads: Some(r.total_reads),
            rating_avg: r.rating_avg,
            rating_count: Some(i64::from(r.rating_count)),
        })
        .collect())
}

async fn list(conn: &mut PgConnection, ask: &Ask) -> Result<StoryListDto, AppError> {
    // Resolve genre and tag; unknown or blocked is an empty list.
    let mut genre_ids: Option<Vec<i16>> = None;
    let mut small_genre = false;
    if let Some(slug) = &ask.genre {
        let rows: Vec<(i16, i64)> = sqlx::query_as(
            "with fam as (select id from catalog.genres \
                 where id = (select id from catalog.genres where slug = $1::citext) \
                    or parent_id = (select id from catalog.genres where slug = $1::citext)) \
             select fam.id, (select count(*) from (select 1 from catalog.story_genres sg \
                 where sg.genre_id = fam.id limit 2000) capped) from fam",
        )
        .bind(slug)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        if rows.is_empty() {
            return Ok(empty());
        }
        small_genre = rows.iter().map(|(_, n)| n).sum::<i64>() < 2_000;
        genre_ids = Some(rows.into_iter().map(|(id, _)| id).collect());
    }
    let mut tag_id: Option<Uuid> = None;
    if let Some(slug) = &ask.tag {
        if blocked_slugs(conn).await?.contains(slug) {
            return Ok(empty());
        }
        let found: Option<Uuid> =
            sqlx::query_scalar("select id from catalog.tags where slug = $1::citext")
                .bind(slug)
                .fetch_optional(&mut *conn)
                .await
                .map_err(db_err)?;
        let Some(id) = found else {
            return Ok(empty());
        };
        tag_id = Some(id);
    }
    let mut small_tag = false;
    if let Some(id) = tag_id {
        let count: i64 = sqlx::query_scalar(
            "select count(*) from (select 1 from catalog.story_tags \
                 where tag_id = $1 limit 2000) small",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
        small_tag = count < 2_000;
    }

    let mut qb = page_query(ask, genre_ids.as_deref(), tag_id, small_genre, small_tag);
    // Without this the planner reads `story_genres` as a whole for the
    // reads/rating sorts with a large genre (pack `cost_at_50000_stories`,
    // measured 2027-01-01; see reports/CT-01.md).
    let mut tx = conn.begin().await.map_err(db_err)?;
    sqlx::query("set local enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let rows: Vec<CardRow> = qb
        .build_query_as()
        .fetch_all(&mut *tx)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    let has_more = rows.len() > ask.limit as usize;
    let mut rows = rows;
    let next_cursor = if has_more {
        rows.get(ask.limit as usize - 1).map(|row| {
            Cursor::encode(&ListCursor {
                v: cursor_value(&ask.sort, &row.sort_value),
                id: row.id,
                h: ask.hash,
            })
            .as_str()
            .to_owned()
        })
    } else {
        None
    };
    rows.truncate(ask.limit as usize);
    Ok(StoryListDto {
        items: cards(conn, rows).await?,
        next_cursor,
    })
}

fn cursor_predicate(qb: &mut QueryBuilder<'static, Postgres>, ask: &Ask) {
    if let (Some(cursor), Some(value)) = (&ask.cursor, &ask.value) {
        match value {
            SortValue::Time(None) => {
                qb.push(format!(" and {} is null and s.id < ", sort_expr(&ask.sort)));
                qb.push_bind(cursor.id);
            }
            SortValue::Time(Some(at)) => {
                qb.push(format!(
                    " and ({} is null or {} < ",
                    sort_expr(&ask.sort),
                    sort_expr(&ask.sort)
                ));
                qb.push_bind(*at);
                qb.push(format!(" or ({} = ", sort_expr(&ask.sort)));
                qb.push_bind(*at);
                qb.push(" and s.id < ");
                qb.push_bind(cursor.id);
                qb.push("))");
            }
            SortValue::Reads(reads) => {
                qb.push(format!(" and ({}, s.id) < (", sort_expr(&ask.sort)));
                qb.push_bind(*reads);
                qb.push(", ");
                qb.push_bind(cursor.id);
                qb.push(")");
            }
            SortValue::Rating(bits) => {
                qb.push(format!(" and ({}, s.id) < (", sort_expr(&ask.sort)));
                qb.push_bind(f64::from_bits(*bits));
                qb.push(", ");
                qb.push_bind(cursor.id);
                qb.push(")");
            }
        }
    }
}

fn page_query(
    ask: &Ask,
    genre_ids: Option<&[i16]>,
    tag_id: Option<Uuid>,
    small_genre: bool,
    small_tag: bool,
) -> QueryBuilder<'static, Postgres> {
    let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(format!(
        "select s.id, s.slug::text as slug, s.title, s.author_id, \
         a.pen_name::text as pen_name, s.progress, s.published_chapter_count, \
         s.last_chapter_at, s.cover_media_id, \
         coalesce(k.total_reads, 0) as total_reads, \
         coalesce(k.rating_count, 0) as rating_count, \
         case when coalesce(k.rating_count, 0) > 0 \
             then k.rating_sum::float8 / k.rating_count end as rating_avg, \
         page.sort_value \
     from (select s.id, {} as sort_value from catalog.stories s where {VISIBLE}",
        value_expr(&ask.sort)
    ));
    if let Some(progress) = &ask.progress {
        qb.push(" and s.progress = ");
        qb.push_bind(progress.clone());
        qb.push("::catalog.story_progress");
    }
    match ask.length.as_deref() {
        Some("short") => {
            qb.push(" and s.published_chapter_count < 100");
        }
        Some("medium") => {
            qb.push(" and s.published_chapter_count between 100 and 500");
        }
        Some("long") => {
            qb.push(" and s.published_chapter_count > 500");
        }
        _ => {}
    }
    if small_genre || small_tag {
        qb.push(" and s.id = any(array(");
        let mut first = true;
        if small_genre {
            qb.push(
                "select distinct story_id from catalog.story_genres \
             where genre_id = any(",
            );
            qb.push_bind(genre_ids.unwrap_or_default().to_vec());
            qb.push("::smallint[])");
            first = false;
        }
        if small_tag {
            if !first {
                qb.push(" intersect ");
            }
            qb.push("select story_id from catalog.story_tags where tag_id = ");
            qb.push_bind(tag_id.unwrap_or_default());
        }
        qb.push("))");
    }
    if let Some(ids) = genre_ids
        && !small_genre
    {
        qb.push(
            " and exists (select 1 from catalog.story_genres sg \
         where sg.story_id = s.id and sg.genre_id = any(",
        );
        qb.push_bind(ids.to_vec());
        qb.push("::smallint[]))");
    }
    if let Some(id) = tag_id
        && !small_tag
    {
        qb.push(
            " and exists (select 1 from catalog.story_tags st \
         where st.story_id = s.id and st.tag_id = ",
        );
        qb.push_bind(id);
        qb.push(")");
    }
    cursor_predicate(&mut qb, ask);
    qb.push(format!(
        " order by {} desc nulls last, s.id desc limit ",
        sort_expr(&ask.sort)
    ));
    qb.push_bind(i64::from(ask.limit) + 1);
    qb.push(format!(
        ") page join catalog.stories s on s.id = page.id \
     join catalog.author_profiles a on a.user_id = s.author_id \
     left join catalog.story_counters k on k.story_id = s.id \
     order by {} desc nulls last, s.id desc",
        sort_expr(&ask.sort)
    ));
    qb
}

fn empty() -> StoryListDto {
    StoryListDto {
        items: Vec::new(),
        next_cursor: None,
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/stories",
    params(
        ("genre" = Option<String>, Query, description = "Genre slug"),
        ("tag" = Option<String>, Query, description = "Tag slug"),
        ("progress" = Option<String>, Query, description = "ongoing, completed or hiatus"),
        ("length" = Option<String>, Query, description = "short, medium or long"),
        ("sort" = Option<String>, Query, description = "updated, reads, rating or new"),
        ("cursor" = Option<String>, Query, description = "Cursor"),
        ("limit" = Option<u32>, Query, description = "How many at most")
    ),
    responses(
        (status = 200, description = "Public stories", body = StoryListDto),
        (status = 422, description = "Bad filter or cursor")
    )
)]
pub async fn list_stories(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    RawQuery(raw): RawQuery,
) -> Response {
    let ask = match parse(&query_params(raw.as_deref())) {
        Ok(ask) => ask,
        Err(err) => return error_response(&err, &request_id),
    };
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        list(&mut conn, &ask).await
    };
    match loaded.await {
        Ok(body) => ([(header::CACHE_CONTROL, CACHE)], Json(body)).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

/// The Bayes prior (ALGORITHMS-MATH §4) from visible stories' counters.
fn prior(rows: &[(f64, f64, f64)]) -> (f64, f64) {
    let rated: Vec<_> = rows.iter().filter(|r| r.0 > 0.0).collect();
    if rated.is_empty() {
        return (0.0, 50.0);
    }
    let total = |f: &dyn Fn(&(f64, f64, f64)) -> f64| rated.iter().map(|r| f(r)).sum::<f64>();
    let mean = total(&|r| r.1) / total(&|r| r.0);
    let denom = total(&|r| r.0 - 1.0);
    if denom <= 0.0 {
        return (mean, 50.0);
    }
    let within = total(&|r| r.2 - r.1 * r.1 / r.0) / denom;
    let big: Vec<_> = rated.iter().filter(|r| r.0 >= 5.0).collect();
    if big.len() < 2 {
        return (mean, 50.0);
    }
    let count = f64::from(u32::try_from(big.len()).unwrap_or(u32::MAX));
    let middle = big.iter().map(|r| r.1 / r.0).sum::<f64>() / count;
    let spread = big
        .iter()
        .map(|r| (r.1 / r.0 - middle).powi(2))
        .sum::<f64>()
        / (count - 1.0);
    let noise = big.iter().map(|r| within / r.0).sum::<f64>() / count;
    let between = spread - noise;
    if between <= 0.0 {
        return (mean, 50.0);
    }
    (mean, (within / between).clamp(3.0, 50.0))
}

async fn refresh(conn: &mut PgConnection) -> Result<(), AppError> {
    let rows: Vec<(f64, f64, f64)> = sqlx::query_as(&format!(
        "select coalesce(k.rating_count, 0)::float8, coalesce(k.rating_sum, 0)::float8, \
             coalesce(k.rating_sq_sum, 0)::float8 \
         from catalog.stories s \
         left join catalog.story_counters k on k.story_id = s.id where {VISIBLE}"
    ))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let (mean, c) = prior(&rows);
    tracing::info!(m = mean, c, "catalog list order refreshed");
    sqlx::query(&format!(
        "update catalog.stories s set \
             list_reads = coalesce(k.total_reads, 0), \
             list_rating = round(((coalesce(k.rating_sum, 0)::float8 + $2 * $1) \
                 / (coalesce(k.rating_count, 0)::float8 + $2))::numeric, 9)::float8 \
         from catalog.stories v \
         left join catalog.story_counters k on k.story_id = v.id \
         where s.id = v.id and {VISIBLE} \
           and (s.list_reads is distinct from coalesce(k.total_reads, 0) \
             or s.list_rating is distinct from \
                 round(((coalesce(k.rating_sum, 0)::float8 + $2 * $1) \
                     / (coalesce(k.rating_count, 0)::float8 + $2))::numeric, 9)::float8)"
    ))
    .bind(mean)
    .bind(c)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

fn refresh_job(
    ctx: JobContext,
    _payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let mut conn = ctx
            .db
            .acquire()
            .await
            .map_err(|e| JobError::Retry(e.into()))?;
        refresh(&mut conn)
            .await
            .map_err(|e| JobError::Retry(e.into()))
    })
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_stories),
    components(schemas(StoryListDto, ListedStoryDto, AuthorDto, CoverDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/stories", get(list_stories))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn no_routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[derive(utoipa::OpenApi)]
#[openapi()]
struct EmptyApi;

fn empty_openapi() -> utoipa::openapi::OpenApi {
    <EmptyApi as utoipa::OpenApi>::openapi()
}

/// The definition of this part (CT-01): its job and the schedule of
/// that job stand here, not in `catalog::module()` (#456). The route
/// and its document stay in `module()`, where the M0 routes have
/// always stood, so this definition adds no route of its own.
#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: no_routes,
        openapi: empty_openapi,
        jobs: &[REFRESH_JOB],
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn document_names_its_routes() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/stories");
    }
}
