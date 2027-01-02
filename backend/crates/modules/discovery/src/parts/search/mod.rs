//! `search` part (CT-05): `GET /search` with its cache, its four places and the marks.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::extract::{Extension, RawQuery, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, Cursor, PageRequest, RequestId, Timestamp};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use tokio::sync::Semaphore;
use unicode_normalization::char::is_combining_mark;

use crate::api::dto::{MarkDto, SearchDto, SearchItemDto};
use catalog::api::dto::{AuthorDto, CoverDto, ListedStoryDto};
use catalog::api::{
    SearchQuery, SortOrder, StoryCard, StoryProgress, bad_filter, check_question, find_stories,
    limit_value, param, query_params, search_words,
};

const CACHE: &str = "public, s-maxage=30";
const LIFETIME: Duration = Duration::from_secs(30);
/// So many searches ask the database at once; the next one waits so long for a place.
static PLACES: Semaphore = Semaphore::const_new(5);
const PATIENCE: Duration = Duration::from_millis(300);
const BUSY: &str = "server.busy";

/// What is wrong with `q`, or its words.
pub(crate) fn question(
    params: &[(String, String)],
    fields: &mut BTreeMap<String, &'static str>,
) -> Vec<String> {
    let text = param(params, "q").unwrap_or_default();
    let words = if text.trim().is_empty() {
        Err("required")
    } else {
        check_question(text)
    };
    words.unwrap_or_else(|why| {
        fields.insert("q".to_owned(), why);
        Vec::new()
    })
}

struct Ask {
    words: Vec<String>,
    query: SearchQuery,
    /// Everything that the answer depends on, apart from the time.
    key: String,
}

fn parse(params: &[(String, String)]) -> Result<Ask, AppError> {
    let mut fields = BTreeMap::new();
    let words = question(params, &mut fields);
    let sort = match param(params, "sort") {
        None => SortOrder::Relevance,
        Some("updated") => SortOrder::Updated,
        Some("reads") => SortOrder::Reads,
        Some("rating") => SortOrder::Rating,
        Some("new") => SortOrder::New,
        Some(_) => {
            fields.insert("sort".to_owned(), "invalid");
            SortOrder::Relevance
        }
    };
    let progress = match param(params, "progress") {
        None => None,
        Some("ongoing") => Some(StoryProgress::Ongoing),
        Some("completed") => Some(StoryProgress::Completed),
        Some("hiatus") => Some(StoryProgress::Hiatus),
        Some(_) => {
            fields.insert("progress".to_owned(), "invalid");
            None
        }
    };
    let limit = limit_value(params, 20, 50, &mut fields).unwrap_or(20);
    if !fields.is_empty() {
        return Err(bad_filter(fields));
    }
    let genre = param(params, "genre");
    let cursor = param(params, "cursor");
    let rest = [param(params, "progress"), param(params, "sort"), cursor];
    Ok(Ask {
        key: serde_json::json!([&words, genre, rest, limit]).to_string(),
        query: SearchQuery {
            text: words.join(" "),
            genre_slug: genre.map(str::to_owned),
            tag_slug: None,
            progress,
            length: None,
            sort,
            page: PageRequest {
                cursor: cursor.map(Cursor::from_raw),
                limit: u16::try_from(limit).unwrap_or(50),
            },
        },
        words,
    })
}

fn card(card: StoryCard) -> ListedStoryDto {
    ListedStoryDto {
        id: card.id.as_uuid(),
        slug: card.slug,
        title: card.title,
        author: AuthorDto {
            user_id: card.author.user_id.as_uuid(),
            pen_name: card.author.pen_name,
            handle: card.author.handle,
        },
        progress: card.progress,
        published_chapter_count: card.published_chapter_count,
        last_chapter_at: card.last_chapter_at,
        cover: card.cover.map(|cover| CoverDto {
            s: cover.s,
            m: cover.m,
            l: cover.l,
            color: cover.color,
        }),
        total_reads: Some(card.total_reads),
        rating_avg: card.rating_avg,
        rating_count: Some(card.rating_count),
    }
}

/// The words of the title that the question names, in characters. `open`: the last word
/// of the question is only a beginning.
fn marks(title: &str, asked: &[&str], open: bool) -> Vec<MarkDto> {
    let fits = |run: &str| {
        let word = search_words(run).concat();
        let last = asked.last().filter(|_| open);
        let begins = last.is_some_and(|last| word.starts_with(last));
        !word.is_empty() && (begins || asked.contains(&word.as_str()))
    };
    let mut marks = Vec::new();
    let (mut run, mut start) = (String::new(), 0_u32);
    // A separator at the end closes the last word.
    let ends = title.char_indices().chain([(title.len(), '\n')]);
    for (place, letter) in ends {
        let place = u32::try_from(place).unwrap_or_default();
        if letter.is_alphanumeric() || is_combining_mark(letter) {
            if run.is_empty() {
                start = place;
            }
            run.push(letter);
            continue;
        }
        if fits(&run) {
            let length = place - start;
            marks.push(MarkDto { start, length });
        }
        run.clear();
    }
    marks
}

async fn load(state: &AppState, ask: &Ask, now: Timestamp) -> Result<SearchDto, AppError> {
    // The place comes first, so that those who wait hold no connection.
    let place = tokio::time::timeout(PATIENCE, PLACES.acquire()).await;
    let Ok(Ok(_place)) = place else {
        return Err(AppError {
            status: 503,
            ..AppError::conflict(BUSY)
        });
    };
    let mut conn = state.db.acquire().await?;
    let found = find_stories(&mut conn, ask.query.clone(), now).await?;
    let asked: Vec<&str> = ask.words.iter().map(String::as_str).collect();
    let items = found.items.into_iter().map(|hit| {
        let marks = match &hit.corrected {
            None => marks(&hit.card.title, &asked, true),
            Some(text) => {
                let corrected: Vec<&str> = text.split(' ').collect();
                let open = corrected.last() == asked.last();
                marks(&hit.card.title, &corrected, open)
            }
        };
        SearchItemDto {
            story: card(hit.card),
            marks,
        }
    });
    Ok(SearchDto {
        items: items.collect(),
        did_you_mean: found.corrected,
        next_cursor: found.next_cursor.map(|c| c.as_str().to_owned()),
    })
}

fn nothing() -> SearchDto {
    SearchDto {
        items: Vec::new(),
        did_you_mean: None,
        next_cursor: None,
    }
}

fn public(found: &SearchDto) -> Response {
    let cache = [(header::CACHE_CONTROL, CACHE)];
    (cache, Json(found)).into_response()
}

async fn answer(state: &AppState, raw: Option<&str>) -> Result<Response, AppError> {
    let ask = parse(&query_params(raw))?;
    if ask.words.is_empty() {
        return Ok(public(&nothing()));
    }
    let now = state.clock.now();
    let window = now.as_offset().unix_timestamp().div_euclid(30);
    let key = format!("vc:discovery:search:{window}:{}", ask.key);
    let found = platform::cache()
        .get_or_load(&key, LIFETIME, || load(state, &ask, now))
        .await?;
    Ok(public(&found))
}

#[utoipa::path(
    get,
    path = "/api/v1/search",
    params(("q" = Option<String>, Query, description = "q"), ("genre" = Option<String>, Query, description = "genre"), ("progress" = Option<String>, Query, description = "progress"), ("sort" = Option<String>, Query, description = "sort"), ("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "The stories found", body = SearchDto))
)]
pub async fn search(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    RawQuery(raw): RawQuery,
) -> Response {
    match answer(&state, raw.as_deref()).await {
        Ok(response) => response,
        Err(error) if error.code == BUSY => {
            let refused = error_response(&error, &request_id);
            ([(header::RETRY_AFTER, "1")], refused).into_response()
        }
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(search),
    components(schemas(SearchDto, SearchItemDto, MarkDto, ListedStoryDto, AuthorDto, CoverDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/search", get(search))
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
        t.documented("GET", "/api/v1/search");
    }
}
