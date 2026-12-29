//! `genres` part: the genre tree, popular tags and tag creation (CT-01).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::{AppError, RequestId, slugify};
use platform::http::error_response;
use platform::{AppState, BackgroundDef, ModuleDef};
use sqlx::{Acquire, PgConnection};
use std::future::Future;
use std::pin::Pin;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::api::dto::{GenreChildDto, GenreDto, GenreListDto, TagDto, TagListDto};
use crate::api::read::db_err;

pub(crate) const VISIBLE: &str =
    "s.review_state = 'approved' and s.published_chapter_count > 0 and s.deleted_at is null";
const CACHE: &str = "public, s-maxage=60, stale-while-revalidate=300";

#[rustfmt::skip]
const SEED: [(i16, Option<i16>, &str); 29] = [
    (1, None, "Tiên hiệp"), (2, None, "Huyền huyễn"), (3, None, "Kiếm hiệp"),
    (4, None, "Đô thị"), (5, None, "Ngôn tình"), (6, None, "Khoa huyễn"),
    (7, None, "Lịch sử"), (8, None, "Kinh dị"), (9, None, "Phiêu lưu"),
    (10, Some(1), "Tu chân"), (11, Some(1), "Hồng hoang"),
    (12, Some(2), "Dị giới"), (13, Some(2), "Cao võ"), (14, Some(2), "Hệ thống"),
    (15, Some(3), "Võ lâm"), (16, Some(4), "Đời thường"), (17, Some(4), "Dị năng"),
    (18, Some(4), "Thương trường"), (19, Some(4), "Thanh xuân vườn trường"),
    (20, Some(5), "Ngôn tình hiện đại"), (21, Some(5), "Ngôn tình cổ đại"),
    (22, Some(5), "Xuyên không"), (23, Some(5), "Trọng sinh"),
    (24, Some(6), "Mạt thế"), (25, Some(6), "Võng du"), (26, Some(7), "Quân sự"),
    (27, Some(7), "Dã sử"), (28, Some(8), "Linh dị"), (29, Some(8), "Trinh thám"),
];

static GENRES_CACHE: Mutex<Option<(i64, GenreListDto)>> = Mutex::new(None);
static TAGS_CACHE: Mutex<Option<(i64, TagListDto)>> = Mutex::new(None);

pub(crate) fn clear_caches() {
    *GENRES_CACHE.lock().unwrap() = None;
    *TAGS_CACHE.lock().unwrap() = None;
}

fn window(state: &AppState) -> i64 {
    state
        .clock
        .now()
        .as_offset()
        .unix_timestamp()
        .div_euclid(300)
}

pub(crate) async fn blocked_slugs(conn: &mut PgConnection) -> Result<HashSet<String>, AppError> {
    let texts: Vec<String> =
        governance::api::setting(conn, governance::api::SettingKey::CatalogBlockedTags).await?;
    Ok(texts.iter().map(|t| slugify(t)).collect())
}

pub(crate) async fn ensure_tags(
    conn: &mut PgConnection,
    names: &[&str],
) -> Result<Vec<Uuid>, AppError> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let mut first: HashMap<String, &str> = HashMap::new();
    for name in names {
        first.entry(slugify(name)).or_insert(name);
    }
    let mut sorted: Vec<String> = first.keys().cloned().collect();
    sorted.sort();
    let ids: Vec<Uuid> = sorted.iter().map(|_| Uuid::now_v7()).collect();
    let shown: Vec<&str> = sorted.iter().map(|s| first[s.as_str()]).collect();
    sqlx::query(
        "insert into catalog.tags (id, slug, name) \
         select u.id, u.slug, u.name from unnest($1::uuid[], $2::text[], $3::text[]) \
             as u(id, slug, name) on conflict (slug) do nothing",
    )
    .bind(&ids)
    .bind(&sorted)
    .bind(&shown)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let rows: Vec<(String, Uuid)> =
        sqlx::query_as("select slug::text, id from catalog.tags where slug = any($1::citext[])")
            .bind(&sorted)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
    let by_slug: HashMap<String, Uuid> = rows.into_iter().collect();
    names
        .iter()
        .map(|name| {
            by_slug
                .get(&slugify(name))
                .copied()
                .ok_or_else(|| AppError::internal(anyhow::anyhow!("tag was not created")))
        })
        .collect()
}

async fn seed(conn: &mut PgConnection) -> Result<(), AppError> {
    sqlx::query("select pg_advisory_xact_lock(730101)")
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    for (id, parent, name) in SEED {
        sqlx::query(
            "insert into catalog.genres (id, parent_id, slug, name, sort_order) \
             values ($1, $2, $3, $4, $5) \
             on conflict (id) do update set parent_id = excluded.parent_id, \
                 slug = excluded.slug, name = excluded.name, sort_order = excluded.sort_order",
        )
        .bind(id)
        .bind(parent)
        .bind(slugify(name))
        .bind(name)
        .bind(i32::from(id))
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

fn seed_task(
    state: AppState,
    _token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        let done = async {
            let mut conn = state.db.acquire().await?;
            let mut tx = conn.begin().await.map_err(db_err)?;
            seed(&mut tx).await?;
            tx.commit().await.map_err(db_err)
        };
        if let Err(err) = done.await {
            tracing::error!(error = %err, "genre seed failed");
        }
    })
}

#[derive(sqlx::FromRow)]
struct GenreRow {
    id: i16,
    parent_id: Option<i16>,
    slug: String,
    name: String,
    story_count: i64,
}

async fn genre_tree(conn: &mut PgConnection) -> Result<GenreListDto, AppError> {
    let rows: Vec<GenreRow> = sqlx::query_as(&format!(
        "select g.id, g.parent_id, g.slug::text as slug, g.name, \
             count(distinct s.id) as story_count \
         from catalog.genres g \
         left join catalog.genres c on c.id = g.id or c.parent_id = g.id \
         left join catalog.story_genres sg on sg.genre_id = c.id \
         left join catalog.stories s on s.id = sg.story_id and {VISIBLE} \
         group by g.id, g.parent_id, g.slug, g.name, g.sort_order \
         order by g.sort_order, g.id"
    ))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut children: HashMap<i16, Vec<GenreChildDto>> = HashMap::new();
    for row in &rows {
        if let Some(parent) = row.parent_id {
            children.entry(parent).or_default().push(GenreChildDto {
                id: row.id,
                slug: row.slug.clone(),
                name: row.name.clone(),
                story_count: row.story_count,
            });
        }
    }
    let items = rows
        .into_iter()
        .filter(|row| row.parent_id.is_none())
        .map(|row| GenreDto {
            children: children.remove(&row.id).unwrap_or_default(),
            id: row.id,
            slug: row.slug,
            name: row.name,
            story_count: row.story_count,
        })
        .collect();
    Ok(GenreListDto { items })
}

async fn popular(conn: &mut PgConnection) -> Result<TagListDto, AppError> {
    let blocked: Vec<String> = blocked_slugs(conn).await?.into_iter().collect();
    let rows: Vec<(String, String, i64)> = sqlx::query_as(&format!(
        "select t.slug::text, t.name, count(distinct s.id) as story_count \
         from catalog.tags t \
         join catalog.story_tags st on st.tag_id = t.id \
         join catalog.stories s on s.id = st.story_id and {VISIBLE} \
         where not (t.slug::text = any($1::text[])) \
         group by t.id, t.slug, t.name \
         order by story_count desc, t.slug::text asc limit 100"
    ))
    .bind(&blocked)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(TagListDto {
        items: rows
            .into_iter()
            .map(|(slug, name, story_count)| TagDto {
                slug,
                name,
                story_count,
            })
            .collect(),
    })
}

fn answer<T: serde::Serialize>(body: T) -> Response {
    ([(header::CACHE_CONTROL, CACHE)], Json(body)).into_response()
}

#[utoipa::path(get, path = "/api/v1/genres",
    responses((status = 200, description = "The genre tree", body = GenreListDto)))]
pub async fn list_genres(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let at = window(&state);
    if let Some((held, body)) = GENRES_CACHE.lock().unwrap().as_ref()
        && *held == at
    {
        return answer(body.clone());
    }
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        genre_tree(&mut conn).await
    };
    match loaded.await {
        Ok(body) => {
            *GENRES_CACHE.lock().unwrap() = Some((at, body.clone()));
            answer(body)
        }
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(get, path = "/api/v1/tags/popular",
    responses((status = 200, description = "Popular tags", body = TagListDto)))]
pub async fn popular_tags(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let at = window(&state);
    if let Some((held, body)) = TAGS_CACHE.lock().unwrap().as_ref()
        && *held == at
    {
        return answer(body.clone());
    }
    let loaded = async {
        let mut conn = state.db.acquire().await?;
        popular(&mut conn).await
    };
    match loaded.await {
        Ok(body) => {
            *TAGS_CACHE.lock().unwrap() = Some((at, body.clone()));
            answer(body)
        }
        Err(err) => error_response(&err, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_genres, popular_tags),
    components(schemas(GenreListDto, GenreDto, GenreChildDto, TagListDto, TagDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/genres", get(list_genres))
        .route("/tags/popular", get(popular_tags))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

const BACKGROUND: &[BackgroundDef] = &[BackgroundDef {
    name: "catalog.genres.seed",
    run: seed_task,
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: BACKGROUND,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn document_names_its_routes() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/genres");
        t.documented("GET", "/api/v1/tags/popular");
    }
}
