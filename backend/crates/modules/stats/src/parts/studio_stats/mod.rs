//! `studio_stats` part: what an author sees about their stories (ST-02).

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Extension, Query, State};
use axum::http::Uri;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use catalog::api::OwnChapter;
use kernel::{AppError, Capability, PageRequest, RequestId, StoryId, Timestamp, UserId};
use platform::access::Cap;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::api::dto::{
    ChapterHeatDto, StatsChangeDto, StatsDayDto, StatsNumbersDto, StatsRange, StudioStatsDto,
};
use crate::api::{ChapterHeat, DayRange, daily_story_stats, db_err, vietnam_day};

type Author = Cap<{ Capability::StoryCreate as u8 }>;

/// The first value of this name in the query.
fn param(uri: &Uri, name: &str) -> Option<String> {
    let Query(pairs) = Query::<Vec<(String, String)>>::try_from_uri(uri).ok()?;
    let mut values = pairs.into_iter().filter(|(key, _)| key == name);
    values.next().map(|(_, value)| value)
}

fn days_of(range: Option<&str>) -> Result<i64, AppError> {
    match range {
        Some("7d") => Ok(7),
        None | Some("30d") => Ok(30),
        Some("90d") => Ok(90),
        Some(_) => {
            let fields = BTreeMap::from([("range".to_owned(), "invalid")]);
            Err(AppError::invalid("stats.bad_filter", fields))
        }
    }
}

async fn own_stories(conn: &mut PgConnection, author: UserId) -> Result<Vec<StoryId>, AppError> {
    let mut page = PageRequest::new(Some(50));
    let mut stories = Vec::new();
    loop {
        let answer = catalog::api::stories_of_author(conn, author, page.clone()).await?;
        stories.extend(answer.items.iter().map(|story| story.id));
        if answer.next_cursor.is_none() || !stories.is_empty() {
            return Ok(stories);
        }
        page.cursor = answer.next_cursor;
    }
}

/// The reads of all stories on a Vietnam day.
///
/// # Errors
/// A database error.
pub async fn reads_on_day(conn: &mut PgConnection, day: Date) -> Result<u64, AppError> {
    let reads: i64 = sqlx::query_scalar(
        "select coalesce(sum(reads), 0)::int8 from stats.story_stats_daily where day = $1",
    )
    .bind(day)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(u64::try_from(reads).unwrap_or(0))
}

async fn heat_of(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<Vec<(OwnChapter, ChapterHeat)>, AppError> {
    let chapters = catalog::api::chapters_of_story(conn, story).await?;
    let ids: Vec<Uuid> = chapters.iter().map(|c| c.id.as_uuid()).collect();
    let rows: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "select chapter_id, sum(reads)::int8, sum(rereads)::int8 \
         from stats.chapter_stats_daily where chapter_id = any($1) group by chapter_id",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let sums: HashMap<Uuid, (i64, i64)> = rows
        .into_iter()
        .map(|(id, reads, rereads)| (id, (reads, rereads)))
        .collect();
    let count = |n: i64| u32::try_from(n).unwrap_or(0);
    Ok(chapters
        .into_iter()
        .map(|chapter| {
            let (reads, rereads) = sums.get(&chapter.id.as_uuid()).copied().unwrap_or((0, 0));
            let heat = ChapterHeat {
                number: chapter.number,
                reads: count(reads),
                rereads: count(rereads),
            };
            (chapter, heat)
        })
        .collect())
}

/// The reads and rereads of each chapter on all days, by number.
///
/// # Errors
/// A database error.
pub async fn chapter_heat(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<Vec<ChapterHeat>, AppError> {
    let heat = heat_of(conn, story).await?;
    Ok(heat.into_iter().map(|(_, heat)| heat).collect())
}

/// β of the heat: few reads are pulled to the average of the story. At least 5, so that one
/// reread of one read never beats 40 of 100.
fn beta(heat: &[(OwnChapter, ChapterHeat)]) -> Option<f64> {
    let reads: f64 = heat.iter().map(|(_, one)| f64::from(one.reads)).sum();
    let again: f64 = heat.iter().map(|(_, one)| f64::from(one.rereads)).sum();
    (again > 0.0).then(|| (2.0 * (reads - again) / again).max(0.0))
}

fn level(heat: ChapterHeat, beta: Option<f64>) -> u32 {
    let Some(beta) = beta.filter(|_| heat.reads > 0) else {
        return 0;
    };
    let ratio = (f64::from(heat.rereads) + 2.0) / (f64::from(heat.reads) + 2.0 + beta);
    // 1 for an average chapter.
    let heat = ratio * (2.0 + beta) / 2.0;
    let limits = [0.5, 1.0, 1.5, 2.0];
    limits.iter().map(|limit| u32::from(heat >= *limit)).sum()
}

const EMPTY: StatsNumbersDto = StatsNumbersDto {
    reads: 0,
    follows: 0,
    comments: 0,
    ratings: 0,
};

fn add(sum: &mut StatsNumbersDto, more: StatsNumbersDto) {
    sum.reads += more.reads;
    sum.follows += more.follows;
    sum.comments += more.comments;
    sum.ratings += more.ratings;
}

fn change(now: u32, before: u32) -> Option<f64> {
    (before > 0).then(|| (f64::from(now) - f64::from(before)) / f64::from(before))
}

async fn answer(
    state: &AppState,
    author: UserId,
    now: Timestamp,
    uri: &Uri,
) -> Result<StudioStatsDto, AppError> {
    let days = days_of(param(uri, "range").as_deref())?;
    let mut conn = state.db.acquire().await?;
    let own = own_stories(&mut conn, author).await?;
    let one = match param(uri, "storyId") {
        None => None,
        Some(text) => {
            let id = text.parse::<StoryId>().ok().filter(|id| own.contains(id));
            Some(id.ok_or_else(catalog::api::story_not_found)?)
        }
    };
    let stories = one.map_or(own, |id| vec![id]);

    let _ = vietnam_day(now);
    let today = now.as_offset().date();
    let first = today - Duration::days(days - 1);
    let range = DayRange {
        from: first - Duration::days(days),
        to: today,
    };
    let (mut by_day, mut before) = (BTreeMap::<Date, StatsNumbersDto>::new(), EMPTY);
    for row in daily_story_stats(&mut conn, &stories, range).await? {
        let numbers = StatsNumbersDto {
            reads: row.reads,
            follows: row.follows,
            comments: row.comments,
            ratings: row.ratings,
        };
        if row.day < first {
            add(&mut before, numbers);
        } else {
            add(by_day.entry(row.day).or_insert(EMPTY), numbers);
        }
    }
    let mut totals = EMPTY;
    let series = (0..days)
        .map(|place| {
            let day = first + Duration::days(place);
            let numbers = by_day.get(&day).copied().unwrap_or(EMPTY);
            add(&mut totals, numbers);
            StatsDayDto {
                day: day.to_string(),
                reads: numbers.reads,
                follows: numbers.follows,
                comments: numbers.comments,
                ratings: numbers.ratings,
                complete: day != today,
            }
        })
        .collect();

    let heat = match one {
        Some(id) => heat_of(&mut conn, id).await?,
        None => Vec::new(),
    };
    let beta = beta(&heat);
    Ok(StudioStatsDto {
        series,
        totals,
        change: StatsChangeDto {
            reads: change(totals.reads, before.reads),
            follows: change(totals.follows, before.follows),
            comments: change(totals.comments, before.comments),
            ratings: change(totals.ratings, before.ratings),
        },
        heat: heat
            .into_iter()
            .map(|(chapter, heat)| ChapterHeatDto {
                number: heat.number,
                title: chapter.title,
                reads: heat.reads,
                rereads: heat.rereads,
                level: level(heat, beta),
            })
            .collect(),
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/stats",
    params(("storyId" = Option<Uuid>, Query, description = "storyId"), ("range" = Option<StatsRange>, Query, description = "range")),
    responses((status = 200, description = "The statistics", body = StudioStatsDto))
)]
pub async fn studio_stats(
    State(state): State<AppState>,
    author: Author,
    Extension(request_id): Extension<RequestId>,
    uri: Uri,
) -> Response {
    let person = author.0;
    match answer(&state, person.id, person.ctx.now, &uri).await {
        Ok(body) => Json(body).into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(studio_stats),
    components(schemas(
        StudioStatsDto,
        StatsDayDto,
        StatsNumbersDto,
        StatsChangeDto,
        ChapterHeatDto,
        StatsRange
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/studio/stats", get(studio_stats))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "stats",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["stats.bad_filter"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_are_documented() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/studio/stats");
    }
}
