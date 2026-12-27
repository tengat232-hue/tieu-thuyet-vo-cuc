//! Release 0.9 step 4: genres, paginated lists, search, covers and Studio.
//! Simple demo-shaped handlers over the real tables; every Studio write is
//! scoped by `author_id = $me`, so a foreign story is 404, never editable.

use std::collections::BTreeMap;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::{
    AppError, BlockDocument, Capability, ChapterId, ParagraphId, RequestId, StoryId, Timestamp,
    UserId, normalize_vi, slugify,
};
use platform::access::Cap;
use platform::http::error_response;
use platform::ports::ObjectKey;
use platform::{AppState, with_tx};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::api::{db_err, events};

const STORY_CREATE: u8 = Capability::StoryCreate as u8;
const STORY_MANAGE: u8 = Capability::StoryManageOwn as u8;
const CHAPTER_MANAGE: u8 = Capability::ChapterManageOwn as u8;
const MEDIA_UPLOAD: u8 = Capability::MediaUpload as u8;
const MAX_COVER_BYTES: usize = 5 * 1024 * 1024;

fn invalid(field: &str, rule: &'static str) -> AppError {
    let mut fields = BTreeMap::new();
    fields.insert(field.to_owned(), rule);
    AppError::invalid("catalog.invalid_story", fields)
}

fn not_found() -> AppError {
    AppError::not_found("catalog.story_not_found")
}

fn respond<T: Serialize>(
    result: Result<T, AppError>,
    request_id: &RequestId,
    status: StatusCode,
) -> Response {
    match result {
        Ok(value) => (status, Json(value)).into_response(),
        Err(err) => error_response(&err, request_id),
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GenreDto {
    pub slug: String,
    pub name: String,
    pub story_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct GenreListDto {
    pub items: Vec<GenreDto>,
}

#[derive(Serialize, Clone, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub author: String,
    pub genre: Option<String>,
    pub genre_slug: Option<String>,
    pub cover_url: Option<String>,
    pub progress: String,
    pub published_chapter_count: i32,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_chapter_at: Option<Timestamp>,
    pub reads: i64,
    pub rating_average: Option<f64>,
    pub rating_count: i64,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPageDto {
    pub items: Vec<CatalogStoryDto>,
    pub page: u32,
    pub page_size: u32,
    pub total: i64,
}

#[derive(sqlx::FromRow)]
struct StoryRow {
    id: Uuid,
    slug: String,
    title: String,
    synopsis: String,
    author: String,
    genre: Option<String>,
    genre_slug: Option<String>,
    cover_url: Option<String>,
    progress: String,
    published_chapter_count: i32,
    last_chapter_at: Option<OffsetDateTime>,
    reads: i64,
    rating_average: Option<f64>,
    rating_count: i64,
}

impl From<StoryRow> for CatalogStoryDto {
    fn from(r: StoryRow) -> Self {
        Self {
            id: r.id,
            slug: r.slug,
            title: r.title,
            synopsis: r.synopsis,
            author: r.author,
            genre: r.genre,
            genre_slug: r.genre_slug,
            cover_url: r.cover_url,
            progress: r.progress,
            published_chapter_count: r.published_chapter_count,
            last_chapter_at: r.last_chapter_at.map(Timestamp::from_offset),
            reads: r.reads,
            rating_average: r.rating_average,
            rating_count: r.rating_count,
        }
    }
}

// cover_url only for an uploaded cover (original_key set); the seed's
// generated SVG leaves it null so the frontend draws the same cover art
// as Home. Reads/rating are the same fields Home and the story page show.
const STORY_SELECT: &str = "select s.id, s.slug::text as slug, s.title, s.synopsis, \
    a.pen_name::text as author, g.name as genre, g.slug as genre_slug, \
    (select '/api/v1/covers/' || m.id::text from media.media m \
     where m.id = s.cover_media_id and m.original_key is not null) as cover_url, \
    s.progress::text as progress, s.published_chapter_count, s.last_chapter_at, \
    (select coalesce(sum(reads), 0)::bigint from stats.story_stats_daily \
     where story_id = s.id) as reads, \
    (select avg(score)::float8 from community.ratings where story_id = s.id) \
     as rating_average, \
    (select count(*) from community.ratings where story_id = s.id) as rating_count \
    from catalog.stories s \
    join catalog.author_profiles a on a.user_id = s.author_id \
    left join catalog.story_genres sg on sg.story_id = s.id \
    left join catalog.genres g on g.slug = sg.genre_slug";

async fn visible_stories(state: &AppState) -> Result<Vec<CatalogStoryDto>, AppError> {
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let rows: Vec<StoryRow> = sqlx::query_as(&format!(
        "{STORY_SELECT} where s.review_state = 'approved' \
         and s.published_chapter_count > 0 and s.deleted_at is null \
         order by s.last_chapter_at desc nulls last, s.id desc"
    ))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    // One genre per story in 0.9; keep the first row per story.
    let mut seen = std::collections::HashSet::new();
    Ok(rows
        .into_iter()
        .filter(|r| seen.insert(r.id))
        .map(CatalogStoryDto::from)
        .collect())
}

fn paginate(items: Vec<CatalogStoryDto>, page: u32, page_size: u32) -> CatalogPageDto {
    let total = i64::try_from(items.len()).unwrap_or(i64::MAX);
    let start = usize::try_from((page - 1) * page_size).unwrap_or(usize::MAX);
    let items = items
        .into_iter()
        .skip(start)
        .take(usize::try_from(page_size).unwrap_or(20))
        .collect();
    CatalogPageDto {
        items,
        page,
        page_size,
        total,
    }
}

#[derive(Deserialize)]
pub struct PageQuery {
    pub genre: Option<String>,
    pub page: Option<u32>,
    #[serde(rename = "pageSize")]
    pub page_size: Option<u32>,
}

fn page_args(page: Option<u32>, page_size: Option<u32>) -> (u32, u32) {
    (
        page.unwrap_or(1).clamp(1, 10_000),
        page_size.unwrap_or(20).clamp(1, 50),
    )
}

#[utoipa::path(get, path = "/api/v1/genres",
    responses((status = 200, description = "Genres with visible story counts", body = GenreListDto)))]
pub async fn list_genres(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    #[derive(sqlx::FromRow)]
    struct Row {
        slug: String,
        name: String,
        story_count: i64,
    }
    let result = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let rows: Vec<Row> = sqlx::query_as(
            "select g.slug, g.name, count(distinct s.id) as story_count \
             from catalog.genres g \
             left join catalog.story_genres sg on sg.genre_slug = g.slug \
             left join catalog.stories s on s.id = sg.story_id \
               and s.review_state = 'approved' and s.published_chapter_count > 0 \
               and s.deleted_at is null \
             group by g.slug, g.name, g.sort_order order by g.sort_order, g.name",
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok::<_, AppError>(GenreListDto {
            items: rows
                .into_iter()
                .map(|r| GenreDto {
                    slug: r.slug,
                    name: r.name,
                    story_count: r.story_count,
                })
                .collect(),
        })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[utoipa::path(get, path = "/api/v1/catalog/stories",
    responses((status = 200, description = "Visible stories, paginated, optional genre slug", body = CatalogPageDto)))]
pub async fn catalog_stories(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<PageQuery>,
) -> Response {
    let (page, page_size) = page_args(query.page, query.page_size);
    let result = visible_stories(&state).await.map(|items| {
        let items = match &query.genre {
            Some(genre) if !genre.is_empty() => items
                .into_iter()
                .filter(|s| {
                    s.genre_slug.as_deref() == Some(genre.as_str())
                        || s.genre.as_deref() == Some(genre.as_str())
                })
                .collect(),
            _ => items,
        };
        paginate(items, page, page_size)
    });
    respond(result, &request_id, StatusCode::OK)
}

#[derive(Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub page: Option<u32>,
    #[serde(rename = "pageSize")]
    pub page_size: Option<u32>,
}

#[utoipa::path(get, path = "/api/v1/search",
    responses((status = 200, description = "Search title and author, accents optional", body = CatalogPageDto)))]
pub async fn search(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<SearchQuery>,
) -> Response {
    let (page, page_size) = page_args(query.page, query.page_size);
    let needle = normalize_vi(query.q.as_deref().unwrap_or_default());
    let result = visible_stories(&state).await.map(|items| {
        let words: Vec<&str> = needle.split_whitespace().collect();
        let mut hits: Vec<CatalogStoryDto> = items
            .into_iter()
            .filter(|s| {
                if words.is_empty() {
                    return true;
                }
                let hay = format!("{} {}", normalize_vi(&s.title), normalize_vi(&s.author));
                words.iter().all(|w| hay.contains(w))
            })
            .collect();
        // Exact (accent-insensitive) title first.
        hits.sort_by_key(|s| normalize_vi(&s.title) != needle);
        paginate(hits, page, page_size)
    });
    respond(result, &request_id, StatusCode::OK)
}

/// Serve a cover: uploaded bytes from the object store, or the generated
/// SVG the demo seed stored. Fixed type, nosniff, sandboxed.
#[utoipa::path(get, path = "/api/v1/covers/{id}",
    responses((status = 200, description = "Cover image"), (status = 404, description = "No cover")))]
pub async fn get_cover(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<Uuid>,
) -> Response {
    let result = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let row = media::api::cover_file(&mut conn, kernel::MediaId::from_uuid(id)).await?;
        let Some(row) = row else {
            return Err(not_found());
        };
        if let Some(svg) = row.variants.get("cover_svg").and_then(|v| v.as_str()) {
            return Ok(("image/svg+xml", Bytes::from(svg.to_owned())));
        }
        let content_type = row
            .variants
            .get("content_type")
            .and_then(|v| v.as_str())
            .unwrap_or("image/jpeg")
            .to_owned();
        let key = row
            .original_key
            .as_deref()
            .and_then(|k| ObjectKey::parse(k).ok())
            .ok_or_else(not_found)?;
        let bytes = state
            .ports
            .store
            .get(&key)
            .await
            .map_err(|e| AppError::internal(anyhow::anyhow!("{e:?}")))?
            .ok_or_else(not_found)?;
        // Leak the small content-type string for a &'static header value is
        // avoided by returning it owned below via a match on known types.
        let known: &'static str = match content_type.as_str() {
            "image/png" => "image/png",
            "image/webp" => "image/webp",
            _ => "image/jpeg",
        };
        Ok((known, bytes))
    }
    .await;
    match result {
        Ok((content_type, bytes)) => (
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CONTENT_SECURITY_POLICY, "sandbox"),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

// ---- Studio ----

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub synopsis: String,
    pub genre_slug: Option<String>,
    pub genre: Option<String>,
    pub cover_url: Option<String>,
    pub review_state: String,
    pub progress: String,
    pub published_chapter_count: i32,
}

#[derive(Serialize, ToSchema)]
pub struct StudioStoryListDto {
    pub items: Vec<StudioStoryDto>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryInput {
    pub title: String,
    #[serde(default)]
    pub synopsis: String,
    pub genre_slug: Option<String>,
}

fn clean_story_input(input: &StoryInput) -> Result<(String, String), AppError> {
    let title = input.title.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(2..=120).contains(&title.chars().count()) {
        return Err(invalid("title", "Tên truyện cần 2–120 ký tự."));
    }
    let synopsis = input.synopsis.trim().to_owned();
    if synopsis.chars().count() > 3_000 {
        return Err(invalid("synopsis", "Tóm tắt tối đa 3.000 ký tự."));
    }
    Ok((title, synopsis))
}

async fn set_genre(
    conn: &mut sqlx::PgConnection,
    story: Uuid,
    genre_slug: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query("delete from catalog.story_genres where story_id = $1")
        .bind(story)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if let Some(slug) = genre_slug.filter(|s| !s.is_empty()) {
        let done = sqlx::query(
            "insert into catalog.story_genres (story_id, genre_slug) \
             select $1, slug from catalog.genres where slug = $2",
        )
        .bind(story)
        .bind(slug)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        if done.rows_affected() == 0 {
            return Err(invalid("genreSlug", "Thể loại không tồn tại."));
        }
    }
    Ok(())
}

async fn studio_story(
    conn: &mut sqlx::PgConnection,
    me: Uuid,
    id: Uuid,
) -> Result<Option<StudioStoryDto>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        slug: String,
        title: String,
        synopsis: String,
        genre_slug: Option<String>,
        genre: Option<String>,
        cover_url: Option<String>,
        review_state: String,
        progress: String,
        published_chapter_count: i32,
    }
    let row: Option<Row> = sqlx::query_as(
        "select s.id, s.slug::text as slug, s.title, s.synopsis, \
         g.slug as genre_slug, g.name as genre, \
         (select '/api/v1/covers/' || m.id::text from media.media m \
          where m.id = s.cover_media_id and m.original_key is not null) as cover_url, \
         s.review_state::text as review_state, s.progress::text as progress, \
         s.published_chapter_count \
         from catalog.stories s \
         left join catalog.story_genres sg on sg.story_id = s.id \
         left join catalog.genres g on g.slug = sg.genre_slug \
         where s.id = $1 and s.author_id = $2 and s.deleted_at is null",
    )
    .bind(id)
    .bind(me)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(|r| StudioStoryDto {
        id: r.id,
        slug: r.slug,
        title: r.title,
        synopsis: r.synopsis,
        genre_slug: r.genre_slug,
        genre: r.genre,
        cover_url: r.cover_url,
        review_state: r.review_state,
        progress: r.progress,
        published_chapter_count: r.published_chapter_count,
    }))
}

#[utoipa::path(get, path = "/api/v1/studio/stories",
    responses((status = 200, description = "My stories", body = StudioStoryListDto)))]
pub async fn my_stories(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<STORY_MANAGE>,
) -> Response {
    let result = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "select id from catalog.stories \
             where author_id = $1 and deleted_at is null order by updated_at desc",
        )
        .bind(person.id.as_uuid())
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let mut items = Vec::new();
        for id in ids {
            if let Some(story) = studio_story(&mut conn, person.id.as_uuid(), id).await? {
                items.push(story);
            }
        }
        Ok::<_, AppError>(StudioStoryListDto { items })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[utoipa::path(post, path = "/api/v1/studio/stories", request_body = StoryInput,
    responses((status = 201, description = "Story created (approved in 0.9; review left out)", body = StudioStoryDto)))]
pub async fn create_story(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<STORY_CREATE>,
    Json(input): Json<StoryInput>,
) -> Response {
    let me = person.id.as_uuid();
    let result = with_tx(&state.db, |conn| {
        Box::pin(async move {
            let (title, synopsis) = clean_story_input(&input)?;
            let profile: Option<Uuid> = sqlx::query_scalar(
                "select user_id from catalog.author_profiles where user_id = $1",
            )
            .bind(me)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
            if profile.is_none() {
                return Err(invalid(
                    "author",
                    "Tài khoản chưa có hồ sơ tác giả (bút danh).",
                ));
            }
            let base = slugify(&title);
            if base.is_empty() {
                return Err(invalid("title", "Tên truyện cần chữ hoặc số."));
            }
            let id = StoryId::new().as_uuid();
            let mut slug = base.clone();
            for n in 2..=100 {
                let done = sqlx::query(
                    "insert into catalog.stories \
                     (id, slug, author_id, title, synopsis, review_state) \
                     values ($1, $2, $3, $4, $5, 'approved') \
                     on conflict (slug) do nothing",
                )
                .bind(id)
                .bind(&slug)
                .bind(me)
                .bind(&title)
                .bind(&synopsis)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
                if done.rows_affected() > 0 {
                    break;
                }
                slug = format!("{base}-{n}");
                if n == 100 {
                    return Err(AppError::conflict("catalog.slug_taken"));
                }
            }
            set_genre(conn, id, input.genre_slug.as_deref()).await?;
            studio_story(conn, me, id).await?.ok_or_else(not_found)
        })
    })
    .await;
    respond(result, &request_id, StatusCode::CREATED)
}

#[utoipa::path(patch, path = "/api/v1/studio/stories/{id}", request_body = StoryInput,
    responses((status = 200, description = "Own story updated", body = StudioStoryDto),
               (status = 404, description = "Not mine or missing")))]
pub async fn update_story(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<STORY_MANAGE>,
    Path(id): Path<Uuid>,
    Json(input): Json<StoryInput>,
) -> Response {
    let me = person.id.as_uuid();
    let result = with_tx(&state.db, |conn| {
        Box::pin(async move {
            let (title, synopsis) = clean_story_input(&input)?;
            let done = sqlx::query(
                "update catalog.stories set title = $3, synopsis = $4, updated_at = now() \
                 where id = $1 and author_id = $2 and deleted_at is null",
            )
            .bind(id)
            .bind(me)
            .bind(&title)
            .bind(&synopsis)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            if done.rows_affected() == 0 {
                return Err(not_found());
            }
            set_genre(conn, id, input.genre_slug.as_deref()).await?;
            studio_story(conn, me, id).await?.ok_or_else(not_found)
        })
    })
    .await;
    respond(result, &request_id, StatusCode::OK)
}

fn cover_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CoverDto {
    pub cover_url: String,
}

/// Raw image bytes as the body; type is decided by magic bytes, never by
/// the file name or the declared content type.
#[utoipa::path(post, path = "/api/v1/studio/stories/{id}/cover",
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 200, description = "Cover stored", body = CoverDto),
               (status = 404, description = "Not mine or missing"),
               (status = 422, description = "Not a JPEG/PNG/WebP or over 5 MB")))]
pub async fn upload_cover(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<MEDIA_UPLOAD>,
    Path(id): Path<Uuid>,
    body: Bytes,
) -> Response {
    let me = person.id.as_uuid();
    let result = async {
        if body.len() > MAX_COVER_BYTES {
            return Err(invalid("cover", "Ảnh bìa tối đa 5 MB."));
        }
        let Some(content_type) = cover_kind(&body) else {
            return Err(invalid("cover", "Chỉ nhận ảnh JPEG, PNG hoặc WebP."));
        };
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let mine: Option<Uuid> = sqlx::query_scalar(
            "select id from catalog.stories \
             where id = $1 and author_id = $2 and deleted_at is null",
        )
        .bind(id)
        .bind(me)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
        if mine.is_none() {
            return Err(not_found());
        }
        let digest = Sha256::digest(&body);
        let hex = digest.iter().fold(String::with_capacity(64), |mut acc, b| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{b:02x}");
            acc
        });
        let blocked = media::api::hash_blocked(&mut conn, &digest[..]).await?;
        if blocked {
            return Err(invalid("cover", "Ảnh này đã bị chặn."));
        }
        let key = ObjectKey::parse(&format!("orig/{hex}"))
            .map_err(|e| AppError::internal(anyhow::anyhow!("{e:?}")))?;
        state
            .ports
            .store
            .put(&key, body.clone())
            .await
            .map_err(|e| AppError::internal(anyhow::anyhow!("{e:?}")))?;
        let media_id = media::api::register_cover(
            &mut conn,
            person.id,
            id,
            &digest[..],
            key.as_str(),
            content_type,
            i64::try_from(body.len()).unwrap_or(i64::MAX),
        )
        .await?
        .as_uuid();
        let done = sqlx::query(
            "update catalog.stories set cover_media_id = $3, updated_at = now() \
             where id = $1 and author_id = $2 and deleted_at is null",
        )
        .bind(id)
        .bind(me)
        .bind(media_id)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        if done.rows_affected() == 0 {
            return Err(not_found());
        }
        Ok::<_, AppError>(CoverDto {
            cover_url: format!("/api/v1/covers/{media_id}"),
        })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StudioChapterDto {
    pub id: Uuid,
    pub story_id: Uuid,
    pub number: Option<i32>,
    pub title: String,
    pub state: String,
    pub body: String,
    pub word_count: i32,
}

#[derive(Serialize, ToSchema)]
pub struct StudioChapterListDto {
    pub items: Vec<StudioChapterDto>,
}

#[derive(Deserialize, ToSchema)]
pub struct ChapterInput {
    pub title: String,
    #[serde(default)]
    pub body: String,
}

fn chapter_doc(body: &str) -> Result<BlockDocument, AppError> {
    if body.chars().count() > 200_000 {
        return Err(invalid("body", "Chương tối đa 200.000 ký tự."));
    }
    let mut n = 0;
    let doc = BlockDocument::from_plain_text(body, || {
        n += 1;
        ParagraphId::new(format!("p{n}"))
    });
    if doc.blocks.is_empty() {
        return Err(invalid("body", "Chương cần ít nhất một đoạn."));
    }
    doc.validate()?;
    Ok(doc)
}

fn clean_chapter_title(title: &str) -> Result<String, AppError> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(1..=150).contains(&title.chars().count()) {
        return Err(invalid("title", "Tên chương cần 1–150 ký tự."));
    }
    Ok(title)
}

async fn chapter_dto(
    conn: &mut sqlx::PgConnection,
    me: Uuid,
    chapter: Uuid,
) -> Result<Option<StudioChapterDto>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        story_id: Uuid,
        number: Option<i32>,
        title: String,
        state: String,
        content: Option<serde_json::Value>,
        word_count: i32,
    }
    let row: Option<Row> = sqlx::query_as(
        "select c.id, c.story_id, c.number, c.title, c.state::text as state, \
         r.content, c.word_count \
         from catalog.chapters c \
         join catalog.stories s on s.id = c.story_id \
         left join catalog.chapter_revisions r on r.id = c.current_revision_id \
         where c.id = $1 and s.author_id = $2 and s.deleted_at is null",
    )
    .bind(chapter)
    .bind(me)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(|r| {
        let body = r
            .content
            .and_then(|v| serde_json::from_value::<BlockDocument>(v).ok())
            .map(|doc| {
                doc.blocks
                    .iter()
                    .map(|b| b.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .unwrap_or_default();
        StudioChapterDto {
            id: r.id,
            story_id: r.story_id,
            number: r.number,
            title: r.title,
            state: r.state,
            body,
            word_count: r.word_count,
        }
    }))
}

#[utoipa::path(get, path = "/api/v1/studio/stories/{id}/chapters",
    responses((status = 200, description = "Chapters of my story, drafts included", body = StudioChapterListDto)))]
pub async fn my_chapters(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<CHAPTER_MANAGE>,
    Path(id): Path<Uuid>,
) -> Response {
    let me = person.id.as_uuid();
    let result = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        let mine: Option<Uuid> = sqlx::query_scalar(
            "select id from catalog.stories \
             where id = $1 and author_id = $2 and deleted_at is null",
        )
        .bind(id)
        .bind(me)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
        if mine.is_none() {
            return Err(not_found());
        }
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "select id from catalog.chapters where story_id = $1 \
             and state in ('draft', 'published') \
             order by number nulls last, created_at",
        )
        .bind(id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let mut items = Vec::new();
        for chapter in ids {
            if let Some(dto) = chapter_dto(&mut conn, me, chapter).await? {
                items.push(dto);
            }
        }
        Ok::<_, AppError>(StudioChapterListDto { items })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[utoipa::path(post, path = "/api/v1/studio/stories/{id}/chapters", request_body = ChapterInput,
    responses((status = 201, description = "Draft chapter saved", body = StudioChapterDto)))]
pub async fn create_chapter(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<CHAPTER_MANAGE>,
    Path(id): Path<Uuid>,
    Json(input): Json<ChapterInput>,
) -> Response {
    let me = person.id.as_uuid();
    let result = with_tx(&state.db, |conn| {
        Box::pin(async move {
            let title = clean_chapter_title(&input.title)?;
            let doc = chapter_doc(&input.body)?;
            let mine: Option<Uuid> = sqlx::query_scalar(
                "select id from catalog.stories \
                 where id = $1 and author_id = $2 and deleted_at is null for update",
            )
            .bind(id)
            .bind(me)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
            if mine.is_none() {
                return Err(not_found());
            }
            let chapter = ChapterId::new().as_uuid();
            let revision = Uuid::now_v7();
            let words = i32::try_from(doc.word_count()).unwrap_or(i32::MAX);
            sqlx::query(
                "insert into catalog.chapters \
                 (id, story_id, title, state, current_revision_id, word_count) \
                 values ($1, $2, $3, 'draft', $4, $5)",
            )
            .bind(chapter)
            .bind(id)
            .bind(&title)
            .bind(revision)
            .bind(words)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            sqlx::query(
                "insert into catalog.chapter_revisions \
                 (id, chapter_id, revision_no, content, word_count, created_by) \
                 values ($1, $2, 1, $3, $4, $5)",
            )
            .bind(revision)
            .bind(chapter)
            .bind(serde_json::to_value(&doc).map_err(|e| AppError::internal(e.into()))?)
            .bind(words)
            .bind(me)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            chapter_dto(conn, me, chapter).await?.ok_or_else(not_found)
        })
    })
    .await;
    respond(result, &request_id, StatusCode::CREATED)
}

#[utoipa::path(patch, path = "/api/v1/studio/chapters/{id}", request_body = ChapterInput,
    responses((status = 200, description = "Draft saved", body = StudioChapterDto),
               (status = 404, description = "Not mine, missing, or already published")))]
pub async fn update_chapter(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<CHAPTER_MANAGE>,
    Path(id): Path<Uuid>,
    Json(input): Json<ChapterInput>,
) -> Response {
    let me = person.id.as_uuid();
    let result = with_tx(&state.db, |conn| {
        Box::pin(async move {
            let title = clean_chapter_title(&input.title)?;
            let doc = chapter_doc(&input.body)?;
            let words = i32::try_from(doc.word_count()).unwrap_or(i32::MAX);
            let revision: Option<Uuid> = sqlx::query_scalar(
                "update catalog.chapters c set title = $3, word_count = $4, updated_at = now() \
                 from catalog.stories s \
                 where c.id = $1 and c.story_id = s.id and s.author_id = $2 \
                   and c.state = 'draft' and s.deleted_at is null \
                 returning c.current_revision_id",
            )
            .bind(id)
            .bind(me)
            .bind(&title)
            .bind(words)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?
            .flatten();
            let Some(revision) = revision else {
                return Err(not_found());
            };
            sqlx::query(
                "update catalog.chapter_revisions set content = $2, word_count = $3 where id = $1",
            )
            .bind(revision)
            .bind(serde_json::to_value(&doc).map_err(|e| AppError::internal(e.into()))?)
            .bind(words)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            chapter_dto(conn, me, id).await?.ok_or_else(not_found)
        })
    })
    .await;
    respond(result, &request_id, StatusCode::OK)
}

/// Publish a draft: number, counters and the `chapter_published` event in
/// one transaction, so the existing M0-18 handler revalidates and warms
/// the story/chapter pages.
#[utoipa::path(post, path = "/api/v1/studio/chapters/{id}/publish",
    responses((status = 200, description = "Chapter published", body = StudioChapterDto),
               (status = 404, description = "Not mine, missing, or already published")))]
pub async fn publish_chapter(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<CHAPTER_MANAGE>,
    Path(id): Path<Uuid>,
) -> Response {
    let me = person.id.as_uuid();
    let ctx = person.ctx.clone();
    let registry = state.registry.clone();
    let result = with_tx(&state.db, |conn| {
        Box::pin(async move {
            #[derive(sqlx::FromRow)]
            struct Row {
                story_id: Uuid,
                word_count: i32,
            }
            let row: Option<Row> = sqlx::query_as(
                "select c.story_id, c.word_count from catalog.chapters c \
                 join catalog.stories s on s.id = c.story_id \
                 where c.id = $1 and s.author_id = $2 and c.state = 'draft' \
                   and s.deleted_at is null \
                 for update of s, c",
            )
            .bind(id)
            .bind(me)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
            let Some(row) = row else {
                return Err(not_found());
            };
            let next: i32 = sqlx::query_scalar(
                "select coalesce(max(number), 0) + 1 from catalog.chapters where story_id = $1",
            )
            .bind(row.story_id)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
            let now = ctx.now.as_offset();
            sqlx::query(
                "update catalog.chapters \
                 set state = 'published', number = $2, published_at = $3, updated_at = $3 \
                 where id = $1",
            )
            .bind(id)
            .bind(next)
            .bind(now)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            sqlx::query(
                "update catalog.stories \
                 set review_state = 'approved', \
                     published_chapter_count = published_chapter_count + 1, \
                     word_count = word_count + $2, \
                     first_published_at = coalesce(first_published_at, $3), \
                     last_chapter_at = $3, updated_at = $3 \
                 where id = $1",
            )
            .bind(row.story_id)
            .bind(i64::from(row.word_count))
            .bind(now)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            let event = events::ChapterPublishedV1 {
                story_id: StoryId::from_uuid(row.story_id),
                chapter_id: ChapterId::from_uuid(id),
                number: u32::try_from(next).unwrap_or(0),
                author_id: UserId::from_uuid(me),
            };
            platform::emit(conn, &registry, &kernel::FixedClock::new(ctx.now), &event)
                .await
                .map_err(AppError::internal)?;
            chapter_dto(conn, me, id).await?.ok_or_else(not_found)
        })
    })
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_genres,
        catalog_stories,
        search,
        get_cover,
        my_stories,
        create_story,
        update_story,
        upload_cover,
        my_chapters,
        create_chapter,
        update_chapter,
        publish_chapter
    ),
    components(schemas(
        GenreDto,
        GenreListDto,
        CatalogStoryDto,
        CatalogPageDto,
        StudioStoryDto,
        StudioStoryListDto,
        StoryInput,
        CoverDto,
        StudioChapterDto,
        StudioChapterListDto,
        ChapterInput
    ))
)]
struct DemoApi;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <DemoApi as utoipa::OpenApi>::openapi()
}
