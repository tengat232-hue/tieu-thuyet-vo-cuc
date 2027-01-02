//! `suggest` part (CT-05): `GET /search/suggest`, answered from a list in memory.

mod index;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Extension, RawQuery, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, RequestId, Timestamp};
use platform::http::error_response;
use platform::{AppState, Db, ModuleDef};
use tokio::sync::MutexGuard;

use crate::api::dto::{SuggestDto, SuggestItemDto};
use crate::parts::search::question;
use catalog::api::dto::CoverDto;
use catalog::api::{bad_filter, limit_value, param, query_params, suggest_entries};

use index::{Index, spoken};

const CACHE: &str = "public, s-maxage=30";
const MOST: u32 = 8;
/// From this age on a new list is built beside the old one.
const RENEW_SECONDS: i64 = 540;
/// A list of this age is not used any more.
const OLD_SECONDS: i64 = 600;
const PAGE: u32 = 1_000;

#[derive(Clone)]
struct Kept {
    built_at: Timestamp,
    index: Arc<Index>,
}

/// The list, and how often it was thrown away: a build from before that is not kept.
static LIST: Mutex<(Option<Kept>, u64)> = Mutex::new((None, 0));
/// Held by the one who builds.
static BUILDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(feature = "testing")]
pub(crate) fn clear() {
    let mut list = LIST.lock().unwrap();
    list.0 = None;
    list.1 += 1;
}

/// The list and its age in seconds.
fn kept(now: Timestamp) -> Option<(Arc<Index>, i64)> {
    let kept = LIST.lock().unwrap().0.clone()?;
    let age = now.as_offset() - kept.built_at.as_offset();
    Some((kept.index, age.whole_seconds()))
}

async fn build(
    db: &Db,
    now: Timestamp,
    building: MutexGuard<'static, ()>,
) -> Result<Arc<Index>, AppError> {
    let round = LIST.lock().unwrap().1;
    let mut entries = Vec::new();
    {
        let mut conn = db.acquire().await?;
        let mut after = None;
        loop {
            let page = suggest_entries(&mut conn, after, PAGE).await?;
            let Some(last) = page.last() else { break };
            after = Some(last.story_id);
            entries.extend(page);
        }
    }
    // Sorting takes longer than other requests should wait.
    let index = tokio::task::spawn_blocking(move || Index::new(entries)).await;
    let index = Arc::new(index.map_err(|e| AppError::internal(e.into()))?);
    let mut list = LIST.lock().unwrap();
    if list.1 == round {
        list.0 = Some(Kept {
            built_at: now,
            index: Arc::clone(&index),
        });
    }
    drop(list);
    drop(building);
    Ok(index)
}

async fn list(state: &AppState) -> Result<Arc<Index>, AppError> {
    let now = state.clock.now();
    if let Some((index, age)) = kept(now)
        && age < OLD_SECONDS
    {
        if age >= RENEW_SECONDS
            && let Ok(building) = BUILDING.try_lock()
        {
            let db = state.db.clone();
            tokio::spawn(async move {
                if let Err(error) = build(&db, now, building).await {
                    tracing::warn!(code = error.code, "the suggestions are not renewed");
                }
            });
        }
        return Ok(index);
    }
    let building = BUILDING.lock().await;
    if let Some((index, age)) = kept(now)
        && age < OLD_SECONDS
    {
        return Ok(index);
    }
    build(&state.db, now, building).await
}

async fn answer(state: &AppState, raw: Option<&str>) -> Result<SuggestDto, AppError> {
    let params = query_params(raw);
    let mut fields = BTreeMap::new();
    let words = question(&params, &mut fields);
    let limit = limit_value(&params, MOST, MOST, &mut fields).unwrap_or(MOST);
    if !fields.is_empty() {
        return Err(bad_filter(fields));
    }
    if words.iter().flat_map(|word| word.chars()).count() < 2 {
        return Ok(SuggestDto { items: Vec::new() });
    }
    let typed = spoken(param(&params, "q").unwrap_or_default());
    let index = list(state).await?;
    let limit = usize::try_from(limit).unwrap_or(1);
    let stories = index.find(&words.join(" "), &typed).into_iter().take(limit);
    let items = stories.map(|story| SuggestItemDto {
        slug: story.slug.clone(),
        title: story.title.clone(),
        pen_name: story.pen_name.clone(),
        cover: story.cover.as_ref().map(|cover| CoverDto {
            s: cover.s.clone(),
            m: cover.m.clone(),
            l: cover.l.clone(),
            color: cover.color.clone(),
        }),
    });
    Ok(SuggestDto {
        items: items.collect(),
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/search/suggest",
    params(("q" = Option<String>, Query, description = "q"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "At most 8 suggestions", body = SuggestDto))
)]
pub async fn suggest(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    RawQuery(raw): RawQuery,
) -> Response {
    match answer(&state, raw.as_deref()).await {
        Ok(found) => ([(header::CACHE_CONTROL, CACHE)], Json(found)).into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(suggest),
    components(schemas(SuggestDto, SuggestItemDto, CoverDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/search/suggest", get(suggest))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "discovery",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// The document of the part names its route (CN-03, CT-05).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/search/suggest");
    }
}
