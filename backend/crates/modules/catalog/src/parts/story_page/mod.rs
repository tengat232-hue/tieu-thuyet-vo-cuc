//! `story_page` part: story details, chapter list, thread and chapter (CT-01).

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, Path, RawQuery, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::{
    AppError, Block, BlockDocument, BlockType, Cursor, Mark, MarkSpan, RequestId, Timestamp,
};
use platform::AppState;
use platform::http::error_response;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{
    AuthorDto, ChapterDto, ChapterItemDto, ChapterListDto, ChapterRowDto, CoverDto, MilestoneDto,
    NameDto, StoryDto, ThreadDto,
};
use crate::api::public::{
    authors, bad_cursor, bad_filter, covers, limit_value, param, query_params,
};
use crate::api::read::{StoryProgress, db_err, public_chapter};
use crate::parts::genres::blocked_slugs;

const PUBLIC_60: &str = "public, s-maxage=60, stale-while-revalidate=300";
const PUBLIC_30: &str = "public, s-maxage=30";

pub(crate) fn valid_slug(slug: &str) -> bool {
    (1..=80).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(sqlx::FromRow)]
struct Head {
    id: Uuid,
    slug: String,
    visible: bool,
    gone: bool,
    old: bool,
}

/// Current slug first, then the history; one query either way.
async fn resolve(conn: &mut PgConnection, slug: &str) -> Result<Option<Head>, AppError> {
    sqlx::query_as(
        "select s.id, s.slug::text as slug, \
             (s.review_state = 'approved' and s.published_chapter_count > 0 \
              and s.deleted_at is null) as visible, \
             (s.review_state = 'hidden' and s.first_published_at is not null \
              and s.deleted_at is null) as gone, \
             (s.slug <> $1::citext) as old \
         from catalog.stories s \
         where s.slug = $1::citext \
            or s.id = (select story_id from catalog.story_slug_history \
                       where slug = $1::citext) \
         order by (s.slug = $1::citext) desc limit 1",
    )
    .bind(slug)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)
}

enum Gate {
    Visible(Head),
    Answer(Response),
}

fn error(code: &'static str, status: u16, cache: &'static str, request_id: &RequestId) -> Response {
    let err = AppError {
        status,
        code,
        fields: None,
        source: None,
        details: None,
    };
    let mut response = error_response(&err, request_id);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

fn bad_slug(request_id: &RequestId) -> Response {
    let mut fields = BTreeMap::new();
    fields.insert("slug".to_owned(), "must match ^[a-z0-9-]{1,80}$");
    error_response(&AppError::invalid("catalog.bad_slug", fields), request_id)
}

async fn gate(state: &AppState, slug: &str, request_id: &RequestId) -> Result<Gate, AppError> {
    let mut conn = state.db.acquire().await?;
    Ok(match resolve(&mut conn, slug).await? {
        Some(head) if head.visible => Gate::Visible(head),
        Some(head) if head.gone => Gate::Answer(error("story.gone", 410, PUBLIC_30, request_id)),
        _ => Gate::Answer(error("catalog.story_not_found", 404, PUBLIC_30, request_id)),
    })
}

fn ok<T: Serialize>(body: T) -> Response {
    ([(header::CACHE_CONTROL, PUBLIC_60)], Json(body)).into_response()
}

#[derive(sqlx::FromRow)]
struct DetailRow {
    id: Uuid,
    slug: String,
    title: String,
    synopsis: String,
    author_id: Uuid,
    pen_name: String,
    progress: StoryProgress,
    published_chapter_count: i32,
    word_count: i64,
    first_published_at: Option<OffsetDateTime>,
    last_chapter_at: Option<OffsetDateTime>,
    cover_media_id: Option<Uuid>,
    total_reads: i64,
    follower_count: i32,
    comment_count: i32,
    rating_count: i32,
    rating_avg: Option<f64>,
}

async fn names_and_chapters(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<
    (
        Vec<(String, String)>,
        Vec<(String, String)>,
        Vec<(i32, String, Option<OffsetDateTime>)>,
    ),
    AppError,
> {
    let genres: Vec<(String, String)> = sqlx::query_as(
        "select g.slug::text, g.name from catalog.story_genres sg \
         join catalog.genres g on g.id = sg.genre_id \
         where sg.story_id = $1 order by g.sort_order, g.id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let blocked: Vec<String> = blocked_slugs(conn).await?.into_iter().collect();
    let tags: Vec<(String, String)> = sqlx::query_as(
        "select t.slug::text, t.name from catalog.story_tags st \
         join catalog.tags t on t.id = st.tag_id \
         where st.story_id = $1 and not (t.slug::text = any($2::text[])) \
         order by t.slug::text",
    )
    .bind(id)
    .bind(&blocked)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let chapters: Vec<(i32, String, Option<OffsetDateTime>)> = sqlx::query_as(
        "select number, title, published_at from catalog.chapters \
         where story_id = $1 and state = 'published' order by number limit 200",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok((genres, tags, chapters))
}

async fn detail(conn: &mut PgConnection, id: Uuid) -> Result<StoryDto, AppError> {
    let row: DetailRow = sqlx::query_as(
        "select s.id, s.slug::text as slug, s.title, s.synopsis, s.author_id, \
             a.pen_name::text as pen_name, s.progress, s.published_chapter_count, \
             s.word_count, \
             coalesce(s.first_published_at, \
                 (select min(published_at) from catalog.chapters \
                  where story_id = s.id and state = 'published')) as first_published_at, \
             s.last_chapter_at, s.cover_media_id, \
             coalesce(k.total_reads, 0) as total_reads, \
             coalesce(k.follower_count, 0) as follower_count, \
             coalesce(k.comment_count, 0) as comment_count, \
             coalesce(k.rating_count, 0) as rating_count, \
             case when coalesce(k.rating_count, 0) > 0 \
                 then k.rating_sum::float8 / k.rating_count end as rating_avg \
         from catalog.stories s \
         join catalog.author_profiles a on a.user_id = s.author_id \
         left join catalog.story_counters k on k.story_id = s.id \
         where s.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let (genres, tags, chapters) = names_and_chapters(conn, id).await?;
    let author = authors(conn, &[(row.author_id, row.pen_name.clone())])
        .await?
        .pop()
        .unwrap_or(AuthorDto {
            user_id: row.author_id,
            pen_name: row.pen_name.clone(),
            handle: None,
        });
    let cover = covers(conn, &[row.cover_media_id]).await?.pop().flatten();
    let first = row.first_published_at.map(Timestamp::from_offset);
    Ok(StoryDto {
        id: row.id,
        slug: row.slug,
        title: row.title,
        synopsis: row.synopsis,
        author,
        progress: row.progress,
        published_chapter_count: u32::try_from(row.published_chapter_count).unwrap_or(0),
        word_count: u64::try_from(row.word_count).unwrap_or(0),
        last_chapter_at: row
            .last_chapter_at
            .map(Timestamp::from_offset)
            .or(first)
            .unwrap_or_else(Timestamp::now),
        chapters: chapters
            .into_iter()
            .filter_map(|(number, title, published_at)| {
                Some(ChapterItemDto {
                    number: u32::try_from(number).ok()?,
                    title,
                    published_at: published_at.map_or_else(Timestamp::now, Timestamp::from_offset),
                })
            })
            .collect(),
        cover,
        genres: Some(
            genres
                .into_iter()
                .map(|(slug, name)| NameDto { slug, name })
                .collect(),
        ),
        tags: Some(
            tags.into_iter()
                .map(|(slug, name)| NameDto { slug, name })
                .collect(),
        ),
        first_published_at: first,
        total_reads: Some(row.total_reads),
        follower_count: Some(i64::from(row.follower_count)),
        comment_count: Some(i64::from(row.comment_count)),
        rating_avg: row.rating_avg,
        rating_count: Some(i64::from(row.rating_count)),
        redirect: None,
    })
}

#[utoipa::path(get, path = "/api/v1/stories/{slug}",
    params(("slug" = String, Path, description = "Story slug")),
    responses(
        (status = 200, description = "Public story", body = StoryDto),
        (status = 404, description = "Story not found"),
        (status = 410, description = "Story gone"),
        (status = 422, description = "Malformed slug")
    ))]
pub async fn get_story(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(slug): Path<String>,
) -> Response {
    if !valid_slug(&slug) {
        return bad_slug(&request_id);
    }
    let head = match gate(&state, &slug, &request_id).await {
        Ok(Gate::Visible(head)) => head,
        Ok(Gate::Answer(answer)) => return answer,
        Err(err) => return error_response(&err, &request_id),
    };
    if head.old {
        return ok(serde_json::json!({ "redirect": head.slug }));
    }
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        detail(&mut conn, head.id).await
    };
    match loaded.await {
        Ok(body) => ok(body),
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(Serialize, Deserialize)]
struct ChapterCursor {
    n: i32,
}

#[utoipa::path(get, path = "/api/v1/stories/{slug}/chapters",
    params(
        ("slug" = String, Path, description = "Story slug"),
        ("cursor" = Option<String>, Query, description = "Cursor"),
        ("limit" = Option<u32>, Query, description = "How many at most, 1000")
    ),
    responses((status = 200, description = "The chapters of the story", body = ChapterListDto)))]
pub async fn list_chapters(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(slug): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    if !valid_slug(&slug) {
        return bad_slug(&request_id);
    }
    let params = query_params(raw.as_deref());
    let mut fields = BTreeMap::new();
    let limit = limit_value(&params, 1_000, 1_000, &mut fields);
    if !fields.is_empty() {
        return error_response(&bad_filter(fields), &request_id);
    }
    let cursor = match param(&params, "cursor") {
        None => None,
        Some(raw) => match Cursor::from_raw(raw).decode::<ChapterCursor>() {
            Ok(cursor) => Some(cursor.n),
            Err(_) => return error_response(&bad_cursor(), &request_id),
        },
    };
    let head = match gate(&state, &slug, &request_id).await {
        Ok(Gate::Visible(head)) => head,
        Ok(Gate::Answer(answer)) => return answer,
        Err(err) => return error_response(&err, &request_id),
    };
    let limit = limit.unwrap_or(1_000);
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        let rows: Vec<(Uuid, i32, String, Option<OffsetDateTime>, i32)> = sqlx::query_as(
            "select id, number, title, published_at, word_count from catalog.chapters \
             where story_id = $1 and state = 'published' and number > $2 \
             order by number limit $3",
        )
        .bind(head.id)
        .bind(cursor.unwrap_or(0))
        .bind(i64::from(limit) + 1)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok::<_, AppError>(rows)
    };
    match loaded.await {
        Ok(rows) => {
            let has_more = rows.len() > limit as usize;
            let page = &rows[..rows.len().min(limit as usize)];
            let next_cursor = if has_more {
                page.last().map(|row| {
                    Cursor::encode(&ChapterCursor { n: row.1 })
                        .as_str()
                        .to_owned()
                })
            } else {
                None
            };
            ok(ChapterListDto {
                items: page
                    .iter()
                    .map(
                        |(id, number, title, published_at, word_count)| ChapterRowDto {
                            id: *id,
                            number: u32::try_from(*number).unwrap_or(0),
                            title: title.clone(),
                            published_at: published_at
                                .map_or_else(Timestamp::now, Timestamp::from_offset),
                            word_count: u32::try_from(*word_count).unwrap_or(0),
                        },
                    )
                    .collect(),
                next_cursor,
            })
        }
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(get, path = "/api/v1/stories/{slug}/thread",
    params(("slug" = String, Path, description = "Story slug")),
    responses((status = 200, description = "Chapter count and milestones", body = ThreadDto)))]
pub async fn get_thread(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(slug): Path<String>,
) -> Response {
    if !valid_slug(&slug) {
        return bad_slug(&request_id);
    }
    let head = match gate(&state, &slug, &request_id).await {
        Ok(Gate::Visible(head)) => head,
        Ok(Gate::Answer(answer)) => return answer,
        Err(err) => return error_response(&err, &request_id),
    };
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        let count: i64 = sqlx::query_scalar(
            "select count(*) from catalog.chapters \
             where story_id = $1 and state = 'published'",
        )
        .bind(head.id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
        let milestones: Vec<(i32, String)> = sqlx::query_as(
            "select c.number, m.title from catalog.story_milestones m \
             join catalog.chapters c on c.id = m.chapter_id \
             where m.story_id = $1 and c.state = 'published' and c.number is not null \
             order by c.number",
        )
        .bind(head.id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok::<_, AppError>((count, milestones))
    };
    match loaded.await {
        Ok((count, milestones)) => ok(ThreadDto {
            chapter_count: u32::try_from(count).unwrap_or(0),
            milestones: milestones
                .into_iter()
                .map(|(number, title)| MilestoneDto {
                    number: u32::try_from(number).unwrap_or(0),
                    title,
                })
                .collect(),
        }),
        Err(err) => error_response(&err, &request_id),
    }
}

fn parse_number(raw: &str) -> Option<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u32 = raw.parse().ok()?;
    (1..=100_000).contains(&value).then_some(value)
}

#[utoipa::path(get, path = "/api/v1/stories/{slug}/chapters/{number}",
    params(
        ("slug" = String, Path, description = "Story slug"),
        ("number" = u32, Path, description = "Chapter number")
    ),
    responses(
        (status = 200, description = "Public chapter", body = ChapterDto),
        (status = 404, description = "Story or chapter not found"),
        (status = 410, description = "Story gone"),
        (status = 422, description = "Malformed slug or chapter number")
    ))]
pub async fn get_chapter(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path((slug, raw_number)): Path<(String, String)>,
) -> Response {
    if !valid_slug(&slug) {
        return bad_slug(&request_id);
    }
    let Some(number) = parse_number(&raw_number) else {
        let mut fields = BTreeMap::new();
        fields.insert("number".to_owned(), "must be an integer in 1..=100000");
        return error_response(
            &AppError::invalid("catalog.bad_chapter_number", fields),
            &request_id,
        );
    };
    let head = match gate(&state, &slug, &request_id).await {
        Ok(Gate::Visible(head)) => head,
        Ok(Gate::Answer(answer)) => return answer,
        Err(err) => return error_response(&err, &request_id),
    };
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        public_chapter(&mut conn, kernel::StoryId::from_uuid(head.id), number).await
    };
    match loaded.await {
        Ok(Some(chapter)) => ok(ChapterDto::from(chapter)),
        Ok(None) => error("catalog.chapter_not_found", 404, PUBLIC_30, &request_id),
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_story, list_chapters, get_thread, get_chapter),
    components(schemas(
        StoryDto,
        AuthorDto,
        CoverDto,
        NameDto,
        ChapterItemDto,
        ChapterListDto,
        ChapterRowDto,
        ThreadDto,
        MilestoneDto,
        ChapterDto,
        BlockDocument,
        Block,
        MarkSpan,
        BlockType,
        Mark
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{slug}", get(get_story))
        .route("/stories/{slug}/chapters", get(list_chapters))
        .route("/stories/{slug}/thread", get(get_thread))
        .route("/stories/{slug}/chapters/{number}", get(get_chapter))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn document_names_its_routes() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/stories/{slug}");
        t.documented("GET", "/api/v1/stories/{slug}/chapters");
        t.documented("GET", "/api/v1/stories/{slug}/thread");
        t.documented("GET", "/api/v1/stories/{slug}/chapters/{number}");
    }
}
