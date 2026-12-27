//! `GET /stories` (M0-35) and `GET /stories/{slug}` (M0-08).

use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId, Timestamp};
use platform::AppState;
use platform::http::error_response;
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::api::{AuthorRef, ListedStory, PublicStory, StoryProgress, db_err, newest_stories};

/// How many stories `GET /stories` gives. The reader cannot ask for another number.
const NEWEST: u32 = 20;

/// Genre, uploaded cover, reads and rating for one story (0.9 one-source
/// numbers: Home, story page, related and cards all show these fields).
/// Kept out of the catalog facade so its shape stays as M0-08/M0-35 made
/// it; reads/ratings live in the stats/community schemas, which the demo
/// handlers already join across, and CM/ST will own this later.
/// `cover_url` is only an uploaded cover (`original_key` set): the seed's
/// generated SVG leaves it null so the frontend draws its cover art.
#[derive(Default, sqlx::FromRow)]
struct Extras {
    id: Uuid,
    genre: Option<String>,
    genre_slug: Option<String>,
    cover_url: Option<String>,
    reads: i64,
    rating_average: Option<f64>,
    rating_count: i64,
}

async fn extras(
    conn: &mut sqlx::PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Extras>, AppError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<Extras> = sqlx::query_as(
        "select s.id, \
         (select g.name from catalog.story_genres sg \
          join catalog.genres g on g.slug = sg.genre_slug where sg.story_id = s.id \
          order by g.sort_order, g.name limit 1) as genre, \
         (select sg.genre_slug from catalog.story_genres sg \
          join catalog.genres g on g.slug = sg.genre_slug where sg.story_id = s.id \
          order by g.sort_order, g.name limit 1) as genre_slug, \
         (select '/api/v1/covers/' || m.id::text from media.media m \
          where m.id = s.cover_media_id and m.original_key is not null) as cover_url, \
         (select coalesce(sum(reads), 0)::bigint from stats.story_stats_daily \
          where story_id = s.id) as reads, \
         (select avg(score)::float8 from community.ratings where story_id = s.id) \
          as rating_average, \
         (select count(*) from community.ratings where story_id = s.id) as rating_count \
         from catalog.stories s where s.id = any($1)",
    )
    .bind(ids)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(rows.into_iter().map(|r| (r.id, r)).collect())
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthorDto {
    pub user_id: Uuid,
    pub pen_name: String,
}

impl From<AuthorRef> for AuthorDto {
    fn from(a: AuthorRef) -> Self {
        Self {
            user_id: a.user_id.as_uuid(),
            pen_name: a.pen_name,
        }
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChapterItemDto {
    pub number: u32,
    pub title: String,
    #[schema(value_type = String, format = DateTime)]
    pub published_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub author: AuthorDto,
    #[schema(value_type = String)]
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    pub word_count: u64,
    #[schema(value_type = String, format = DateTime)]
    pub last_chapter_at: Timestamp,
    pub chapters: Vec<ChapterItemDto>,
    pub genre: Option<String>,
    pub genre_slug: Option<String>,
    pub cover_url: Option<String>,
    pub reads: i64,
    pub rating_average: Option<f64>,
    pub rating_count: i64,
}

impl StoryDto {
    fn new(s: PublicStory, e: Extras) -> Self {
        Self {
            id: s.id.as_uuid(),
            slug: s.slug,
            title: s.title,
            synopsis: s.synopsis,
            author: s.author.into(),
            progress: s.progress,
            published_chapter_count: s.published_chapter_count,
            word_count: s.word_count,
            last_chapter_at: s.last_chapter_at,
            chapters: s
                .chapters
                .into_iter()
                .map(|c| ChapterItemDto {
                    number: c.number,
                    title: c.title,
                    published_at: c.published_at,
                })
                .collect(),
            genre: e.genre,
            genre_slug: e.genre_slug,
            cover_url: e.cover_url,
            reads: e.reads,
            rating_average: e.rating_average,
            rating_count: e.rating_count,
        }
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListedStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub author: AuthorDto,
    #[schema(value_type = String)]
    pub progress: StoryProgress,
    pub published_chapter_count: u32,
    #[schema(value_type = String, format = DateTime)]
    pub last_chapter_at: Timestamp,
    pub genre: Option<String>,
    pub genre_slug: Option<String>,
    pub cover_url: Option<String>,
    pub reads: i64,
    pub rating_average: Option<f64>,
    pub rating_count: i64,
}

impl ListedStoryDto {
    fn new(s: ListedStory, e: Extras) -> Self {
        Self {
            id: s.id.as_uuid(),
            slug: s.slug,
            title: s.title,
            author: s.author.into(),
            progress: s.progress,
            published_chapter_count: s.published_chapter_count,
            last_chapter_at: s.last_chapter_at,
            genre: e.genre,
            genre_slug: e.genre_slug,
            cover_url: e.cover_url,
            reads: e.reads,
            rating_average: e.rating_average,
            rating_count: e.rating_count,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct StoryListDto {
    pub items: Vec<ListedStoryDto>,
}

pub(crate) fn valid_slug(slug: &str) -> bool {
    (1..=80).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[utoipa::path(
    get,
    path = "/api/v1/stories",
    responses(
        (status = 200, description = "The public stories updated last, newest first", body = StoryListDto)
    )
)]
pub async fn list_stories(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
) -> Response {
    let listed = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let stories = newest_stories(&mut conn, NEWEST).await?;
        let ids: Vec<Uuid> = stories.iter().map(|s| s.id.as_uuid()).collect();
        let mut by_id = extras(&mut conn, &ids).await?;
        Ok::<_, AppError>(
            stories
                .into_iter()
                .map(|s| {
                    let e = by_id.remove(&s.id.as_uuid()).unwrap_or_default();
                    ListedStoryDto::new(s, e)
                })
                .collect::<Vec<_>>(),
        )
    };
    match listed.await {
        Ok(items) => {
            let cache = "public, s-maxage=60, stale-while-revalidate=300";
            (
                [(header::CACHE_CONTROL, cache)],
                Json(StoryListDto { items }),
            )
                .into_response()
        }
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}",
    params(("slug" = String, Path, description = "Story slug")),
    responses(
        (status = 200, description = "Public story", body = StoryDto),
        (status = 404, description = "Story not found"),
        (status = 422, description = "Malformed slug")
    )
)]
pub async fn get_story(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
    Path(slug): Path<String>,
) -> Response {
    if !valid_slug(&slug) {
        let mut fields = BTreeMap::new();
        fields.insert("slug".to_owned(), "must match ^[a-z0-9-]{1,80}$");
        return error_response(&AppError::invalid("catalog.bad_slug", fields), &request_id);
    }
    let mut conn = match state.db.pool().acquire().await {
        Ok(conn) => conn,
        Err(e) => {
            return error_response(&AppError::internal(anyhow::Error::from(e)), &request_id);
        }
    };
    let found = async {
        let story = crate::api::public_story_by_slug(&mut conn, &slug).await?;
        match story {
            Some(story) => {
                let mut by_id = extras(&mut conn, &[story.id.as_uuid()]).await?;
                let e = by_id.remove(&story.id.as_uuid()).unwrap_or_default();
                Ok::<_, AppError>(Some(StoryDto::new(story, e)))
            }
            None => Ok(None),
        }
    }
    .await;
    match found {
        Ok(Some(story)) => {
            let mut response = Json(story).into_response();
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, s-maxage=60, stale-while-revalidate=300"),
            );
            response
        }
        Ok(None) => {
            let mut response =
                error_response(&AppError::not_found("catalog.story_not_found"), &request_id);
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, s-maxage=30"),
            );
            response
        }
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_stories, get_story),
    components(schemas(StoryListDto, ListedStoryDto, StoryDto, AuthorDto, ChapterItemDto))
)]
struct StoryApi;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <StoryApi as utoipa::OpenApi>::openapi()
}
