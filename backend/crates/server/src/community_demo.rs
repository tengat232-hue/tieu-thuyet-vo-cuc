//! Release 0.9 step 5 (issue #367): comments, ratings, simple rankings and
//! admin numbers over the real tables (CM-01/CM-02 shapes, demo depth).
//! Lives in the server crate like `demo_seed`, because the demo queries join
//! several module schemas; the real CM-01/CM-02 parts will own this later.
//! Plain text only: bodies are stored and returned as text, the page escapes
//! them. Capability is checked on the backend for every write; the verified
//! e-mail and MFA gates of `Cap` are left out for the demo so a freshly
//! registered reader and the seeded admin can walk the whole site.

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use kernel::{Actor, AppError, Capability, RequestId};
use platform::access::Session;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

fn db_err(err: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::new(err))
}

fn invalid(field: &str, rule: &'static str) -> AppError {
    let mut fields = BTreeMap::new();
    fields.insert(field.to_owned(), rule);
    AppError::invalid("community.invalid", fields)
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

type Conn = sqlx::pool::PoolConnection<sqlx::Postgres>;

async fn conn(state: &AppState) -> Result<Conn, AppError> {
    state.db.pool().acquire().await.map_err(db_err)
}

/// A story the public may see; hidden/deleted/draft stories are 404 here.
async fn visible_story(conn: &mut Conn, slug: &str) -> Result<(Uuid, Uuid), AppError> {
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select id, author_id from catalog.stories \
         where slug = $1::citext and review_state = 'approved' \
           and published_chapter_count > 0 and deleted_at is null",
    )
    .bind(slug)
    .fetch_optional(&mut **conn)
    .await
    .map_err(db_err)?;
    row.ok_or_else(|| AppError::not_found("catalog.story_not_found"))
}

async fn visible_chapter(conn: &mut Conn, story_id: Uuid, number: i32) -> Result<Uuid, AppError> {
    let row: Option<(Uuid,)> = sqlx::query_as(
        "select id from catalog.chapters \
         where story_id = $1 and number = $2 and state = 'published'",
    )
    .bind(story_id)
    .bind(number)
    .fetch_optional(&mut **conn)
    .await
    .map_err(db_err)?;
    row.map(|r| r.0)
        .ok_or_else(|| AppError::not_found("catalog.chapter_not_found"))
}

fn stamp(at: OffsetDateTime) -> String {
    at.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

// ---------------------------------------------------------------- comments

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReplyDto {
    pub id: Uuid,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommentDto {
    pub id: Uuid,
    pub author: String,
    pub body: String,
    pub created_at: String,
    pub replies: Vec<ReplyDto>,
}

#[derive(Serialize, ToSchema)]
pub struct CommentListDto {
    pub items: Vec<CommentDto>,
}

#[derive(Deserialize)]
pub struct CommentsQuery {
    pub chapter: Option<i32>,
}

#[derive(sqlx::FromRow)]
struct CommentRow {
    id: Uuid,
    parent_id: Option<Uuid>,
    author: String,
    body: String,
    created_at: OffsetDateTime,
}

#[utoipa::path(get, path = "/api/v1/stories/{slug}/comments",
    params(("slug" = String, Path), ("chapter" = Option<i32>, Query)),
    responses((status = 200, description = "Visible comments, one reply level", body = CommentListDto)))]
pub async fn list_comments(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(slug): Path<String>,
    Query(query): Query<CommentsQuery>,
) -> Response {
    let result = async {
        let mut conn = conn(&state).await?;
        let (story_id, _) = visible_story(&mut conn, &slug).await?;
        let chapter_id = match query.chapter {
            Some(number) => Some(visible_chapter(&mut conn, story_id, number).await?),
            None => None,
        };
        let rows: Vec<CommentRow> = sqlx::query_as(
            "select c.id, c.parent_id, u.display_name as author, c.body, c.created_at \
             from community.comments c join identity.users u on u.id = c.user_id \
             where c.story_id = $1 and c.chapter_id is not distinct from $2 \
               and not c.hidden \
             order by c.created_at asc, c.id asc limit 200",
        )
        .bind(story_id)
        .bind(chapter_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let mut items: Vec<CommentDto> = Vec::new();
        let mut replies: Vec<CommentRow> = Vec::new();
        for row in rows {
            if row.parent_id.is_none() {
                items.push(CommentDto {
                    id: row.id,
                    author: row.author,
                    body: row.body,
                    created_at: stamp(row.created_at),
                    replies: Vec::new(),
                });
            } else {
                replies.push(row);
            }
        }
        for reply in replies {
            if let Some(parent) = items.iter_mut().find(|c| Some(c.id) == reply.parent_id) {
                parent.replies.push(ReplyDto {
                    id: reply.id,
                    author: reply.author,
                    body: reply.body,
                    created_at: stamp(reply.created_at),
                });
            }
        }
        items.reverse();
        Ok(CommentListDto { items })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateCommentRequest {
    pub body: String,
    pub chapter_number: Option<i32>,
    pub parent_id: Option<Uuid>,
}

/// Trim, cap blank lines at one (CM-01: at most 2 line breaks in a row).
fn clean_body(raw: &str) -> Result<String, AppError> {
    let mut out = String::new();
    let mut breaks = 0usize;
    for ch in raw.trim().chars() {
        if ch == '\n' {
            breaks += 1;
            if breaks <= 2 {
                out.push(ch);
            }
        } else {
            breaks = 0;
            out.push(ch);
        }
    }
    let len = out.chars().count();
    if len == 0 || len > 2000 {
        return Err(invalid("body", "1-2000 characters"));
    }
    Ok(out)
}

#[utoipa::path(post, path = "/api/v1/stories/{slug}/comments",
    params(("slug" = String, Path)),
    request_body = CreateCommentRequest,
    responses((status = 201, description = "Created comment", body = CommentDto)))]
pub async fn create_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(slug): Path<String>,
    Json(req): Json<CreateCommentRequest>,
) -> Response {
    let result = async {
        person.ctx.actor.require(Capability::CommentCreate)?;
        let body = clean_body(&req.body)?;
        let mut conn = conn(&state).await?;
        let (story_id, _) = visible_story(&mut conn, &slug).await?;
        let chapter_id = match req.chapter_number {
            Some(number) => Some(visible_chapter(&mut conn, story_id, number).await?),
            None => None,
        };
        // One reply level: a reply to a reply joins the first comment, and
        // the parent must belong to the same place (CM-01).
        let parent_id = match req.parent_id {
            Some(parent) => {
                let row: Option<(Option<Uuid>,)> = sqlx::query_as(
                    "select parent_id from community.comments \
                     where id = $1 and story_id = $2 \
                       and chapter_id is not distinct from $3 and not hidden",
                )
                .bind(parent)
                .bind(story_id)
                .bind(chapter_id)
                .fetch_optional(&mut *conn)
                .await
                .map_err(db_err)?;
                let (grandparent,) = row.ok_or_else(|| AppError::not_found("comment.not_found"))?;
                Some(grandparent.unwrap_or(parent))
            }
            None => None,
        };
        let row: CommentRow = sqlx::query_as(
            "insert into community.comments (id, story_id, chapter_id, user_id, parent_id, body) \
             values ($1, $2, $3, $4, $5, $6) \
             returning id, parent_id, \
               (select display_name from identity.users where id = $4) as author, \
               body, created_at",
        )
        .bind(Uuid::now_v7())
        .bind(story_id)
        .bind(chapter_id)
        .bind(person.id.as_uuid())
        .bind(parent_id)
        .bind(&body)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok(CommentDto {
            id: row.id,
            author: row.author,
            body: row.body,
            created_at: stamp(row.created_at),
            replies: Vec::new(),
        })
    }
    .await;
    respond(result, &request_id, StatusCode::CREATED)
}

// ----------------------------------------------------------------- ratings

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommunityDto {
    pub rating_average: Option<f64>,
    pub rating_count: i64,
    pub followers: i64,
    pub reads: i64,
    pub comments: i64,
    pub my_rating: Option<i16>,
}

async fn community_of(
    conn: &mut Conn,
    story_id: Uuid,
    me: Option<Uuid>,
) -> Result<CommunityDto, AppError> {
    let row: (Option<f64>, i64, i64, i64, i64, Option<i16>) = sqlx::query_as(
        "select (select avg(score)::float8 from community.ratings where story_id = $1), \
                (select count(*) from community.ratings where story_id = $1), \
                (select count(*) from library.entries where story_id = $1 and following), \
                (select coalesce(sum(reads), 0)::bigint from stats.story_stats_daily where story_id = $1), \
                (select count(*) from community.comments where story_id = $1 and not hidden), \
                (select score from community.ratings where story_id = $1 and user_id = $2)",
    )
    .bind(story_id)
    .bind(me)
    .fetch_one(&mut **conn)
    .await
    .map_err(db_err)?;
    Ok(CommunityDto {
        rating_average: row.0,
        rating_count: row.1,
        followers: row.2,
        reads: row.3,
        comments: row.4,
        my_rating: row.5,
    })
}

#[utoipa::path(get, path = "/api/v1/stories/{slug}/community",
    params(("slug" = String, Path)),
    responses((status = 200, description = "Rating, followers, reads, comments", body = CommunityDto)))]
pub async fn get_community(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    actor: Option<Extension<Actor>>,
    Path(slug): Path<String>,
) -> Response {
    let me = actor
        .and_then(|Extension(a)| a.user_id())
        .map(|id| id.as_uuid());
    let result = async {
        let mut conn = conn(&state).await?;
        let (story_id, _) = visible_story(&mut conn, &slug).await?;
        community_of(&mut conn, story_id, me).await
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[derive(Deserialize, ToSchema)]
pub struct RatingRequest {
    pub score: i16,
}

#[utoipa::path(put, path = "/api/v1/stories/{slug}/rating",
    params(("slug" = String, Path)),
    request_body = RatingRequest,
    responses((status = 200, description = "Updated community numbers", body = CommunityDto)))]
pub async fn put_rating(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(slug): Path<String>,
    Json(req): Json<RatingRequest>,
) -> Response {
    let result = async {
        person.ctx.actor.require(Capability::RatingCreate)?;
        if !(1..=5).contains(&req.score) {
            return Err(invalid("score", "1-5"));
        }
        let mut conn = conn(&state).await?;
        let (story_id, author_id) = visible_story(&mut conn, &slug).await?;
        if author_id == person.id.as_uuid() {
            return Err(AppError::forbidden("rating.own_story"));
        }
        sqlx::query(
            "insert into community.ratings (user_id, story_id, score) values ($1, $2, $3) \
             on conflict (user_id, story_id) \
             do update set score = excluded.score, updated_at = now()",
        )
        .bind(person.id.as_uuid())
        .bind(story_id)
        .bind(req.score)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        community_of(&mut conn, story_id, Some(person.id.as_uuid())).await
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

// ---------------------------------------------------------------- rankings

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RankingItemDto {
    pub slug: String,
    pub title: String,
    pub author: String,
    pub reads: i64,
    pub rating_average: Option<f64>,
    pub rating_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct RankingDto {
    pub period: String,
    pub items: Vec<RankingItemDto>,
}

#[derive(Deserialize)]
pub struct RankingQuery {
    pub period: Option<String>,
}

#[utoipa::path(get, path = "/api/v1/rankings",
    params(("period" = Option<String>, Query, description = "day | week | all")),
    responses((status = 200, description = "Stories by simple read count", body = RankingDto)))]
pub async fn rankings(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<RankingQuery>,
) -> Response {
    let period = query.period.unwrap_or_else(|| "week".to_owned());
    let result = async {
        let days: Option<i32> = match period.as_str() {
            "day" => Some(0),
            "week" => Some(6),
            "all" => None,
            _ => return Err(invalid("period", "day | week | all")),
        };
        let mut conn = conn(&state).await?;
        // Simple read counts only; ST-01 false-read protection is left out.
        let rows: Vec<(String, String, String, i64, Option<f64>, i64)> = sqlx::query_as(
            "select s.slug::text, s.title, a.pen_name::text, \
                    coalesce(sum(d.reads), 0)::bigint as reads, \
                    (select avg(score)::float8 from community.ratings r where r.story_id = s.id), \
                    (select count(*) from community.ratings r where r.story_id = s.id) \
             from catalog.stories s \
             join catalog.author_profiles a on a.user_id = s.author_id \
             left join stats.story_stats_daily d on d.story_id = s.id \
               and ($1::int is null or d.day >= current_date - $1) \
             where s.review_state = 'approved' and s.published_chapter_count > 0 \
               and s.deleted_at is null \
             group by s.id, a.pen_name \
             order by reads desc, s.last_chapter_at desc nulls last limit 20",
        )
        .bind(days)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok(RankingDto {
            period: period.clone(),
            items: rows
                .into_iter()
                .map(|r| RankingItemDto {
                    slug: r.0,
                    title: r.1,
                    author: r.2,
                    reads: r.3,
                    rating_average: r.4,
                    rating_count: r.5,
                })
                .collect(),
        })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

// ------------------------------------------------------------ story numbers

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoryNumberDto {
    pub slug: String,
    pub reads: i64,
    pub rating_average: Option<f64>,
    pub rating_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct StoryNumberListDto {
    pub items: Vec<StoryNumberDto>,
}

/// Reads/rating for every visible story, one source for Home, story page,
/// related, genres and search cards. Lives here, not in catalog, because
/// the numbers are stats/community tables (archtest M0-33).
#[utoipa::path(get, path = "/api/v1/story-numbers",
    responses((status = 200, description = "Reads and rating per visible story", body = StoryNumberListDto)))]
pub async fn story_numbers(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let result = async {
        let mut conn = conn(&state).await?;
        let rows: Vec<(String, i64, Option<f64>, i64)> = sqlx::query_as(
            "select s.slug::text, \
                    (select coalesce(sum(reads), 0)::bigint \
                     from stats.story_stats_daily where story_id = s.id), \
                    (select avg(score)::float8 from community.ratings where story_id = s.id), \
                    (select count(*) from community.ratings where story_id = s.id) \
             from catalog.stories s \
             where s.review_state = 'approved' and s.published_chapter_count > 0 \
               and s.deleted_at is null \
             order by s.slug",
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok(StoryNumberListDto {
            items: rows
                .into_iter()
                .map(|r| StoryNumberDto {
                    slug: r.0,
                    reads: r.1,
                    rating_average: r.2,
                    rating_count: r.3,
                })
                .collect(),
        })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

// ------------------------------------------------------------------- admin

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminStoryDto {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub author: String,
    pub hidden: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminCommentDto {
    pub id: Uuid,
    pub story_title: String,
    pub author: String,
    pub body: String,
    pub hidden: bool,
    pub created_at: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminOverviewDto {
    pub users: i64,
    pub stories: i64,
    pub chapters: i64,
    pub reads: i64,
    pub comments: i64,
    pub story_list: Vec<AdminStoryDto>,
    pub comment_list: Vec<AdminCommentDto>,
}

#[utoipa::path(get, path = "/api/v1/admin/demo/overview",
    responses((status = 200, description = "Admin numbers and hide lists", body = AdminOverviewDto)))]
pub async fn admin_overview(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
) -> Response {
    let result = async {
        person.ctx.actor.require(Capability::AdminDashboardView)?;
        let mut conn = conn(&state).await?;
        let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "select (select count(*) from identity.users where deleted_at is null), \
                    (select count(*) from catalog.stories where deleted_at is null \
                       and review_state in ('approved', 'hidden')), \
                    (select count(*) from catalog.chapters where state = 'published'), \
                    (select coalesce(sum(reads), 0)::bigint from stats.story_stats_daily), \
                    (select count(*) from community.comments)",
        )
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
        let stories: Vec<(Uuid, String, String, String, bool)> = sqlx::query_as(
            "select s.id, s.slug::text, s.title, a.pen_name::text, \
                    (s.review_state = 'hidden') \
             from catalog.stories s \
             join catalog.author_profiles a on a.user_id = s.author_id \
             where s.deleted_at is null and s.review_state in ('approved', 'hidden') \
             order by s.last_chapter_at desc nulls last limit 50",
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let comments: Vec<(Uuid, String, String, String, bool, OffsetDateTime)> = sqlx::query_as(
            "select c.id, s.title, u.display_name, c.body, c.hidden, c.created_at \
             from community.comments c \
             join catalog.stories s on s.id = c.story_id \
             join identity.users u on u.id = c.user_id \
             order by c.created_at desc limit 50",
        )
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        Ok(AdminOverviewDto {
            users: counts.0,
            stories: counts.1,
            chapters: counts.2,
            reads: counts.3,
            comments: counts.4,
            story_list: stories
                .into_iter()
                .map(|r| AdminStoryDto {
                    id: r.0,
                    slug: r.1,
                    title: r.2,
                    author: r.3,
                    hidden: r.4,
                })
                .collect(),
            comment_list: comments
                .into_iter()
                .map(|r| AdminCommentDto {
                    id: r.0,
                    story_title: r.1,
                    author: r.2,
                    body: r.3,
                    hidden: r.4,
                    created_at: stamp(r.5),
                })
                .collect(),
        })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[derive(Deserialize, ToSchema)]
pub struct HideRequest {
    pub hidden: bool,
}

#[derive(Serialize, ToSchema)]
pub struct HiddenDto {
    pub hidden: bool,
}

#[utoipa::path(post, path = "/api/v1/admin/demo/stories/{id}/hide",
    params(("id" = Uuid, Path)), request_body = HideRequest,
    responses((status = 200, description = "Story hidden or restored", body = HiddenDto)))]
pub async fn admin_hide_story(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<Uuid>,
    Json(req): Json<HideRequest>,
) -> Response {
    let result = async {
        person.ctx.actor.require(Capability::StoryHideAny)?;
        let mut conn = conn(&state).await?;
        let done = sqlx::query(
            "update catalog.stories \
             set review_state = case when $2 then 'hidden'::catalog.review_state \
                                     else 'approved'::catalog.review_state end, \
                 updated_at = now() \
             where id = $1 and deleted_at is null \
               and review_state in ('approved', 'hidden')",
        )
        .bind(id)
        .bind(req.hidden)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        if done.rows_affected() == 0 {
            return Err(AppError::not_found("catalog.story_not_found"));
        }
        Ok(HiddenDto { hidden: req.hidden })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

#[utoipa::path(post, path = "/api/v1/admin/demo/comments/{id}/hide",
    params(("id" = Uuid, Path)), request_body = HideRequest,
    responses((status = 200, description = "Comment hidden or restored", body = HiddenDto)))]
pub async fn admin_hide_comment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<Uuid>,
    Json(req): Json<HideRequest>,
) -> Response {
    let result = async {
        person.ctx.actor.require(Capability::CommentHideAny)?;
        let mut conn = conn(&state).await?;
        let done = sqlx::query("update community.comments set hidden = $2 where id = $1")
            .bind(id)
            .bind(req.hidden)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        if done.rows_affected() == 0 {
            return Err(AppError::not_found("comment.not_found"));
        }
        Ok(HiddenDto { hidden: req.hidden })
    }
    .await;
    respond(result, &request_id, StatusCode::OK)
}

// ------------------------------------------------------------------- wiring

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route(
            "/stories/{slug}/comments",
            get(list_comments).post(create_comment),
        )
        .route("/stories/{slug}/community", get(get_community))
        .route("/stories/{slug}/rating", put(put_rating))
        .route("/rankings", get(rankings))
        .route("/story-numbers", get(story_numbers))
        .route("/admin/demo/overview", get(admin_overview))
        .route("/admin/demo/stories/{id}/hide", post(admin_hide_story))
        .route("/admin/demo/comments/{id}/hide", post(admin_hide_comment))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_comments,
        create_comment,
        get_community,
        put_rating,
        rankings,
        story_numbers,
        admin_overview,
        admin_hide_story,
        admin_hide_comment
    ),
    components(schemas(
        CommentDto,
        ReplyDto,
        CommentListDto,
        CreateCommentRequest,
        CommunityDto,
        RatingRequest,
        RankingItemDto,
        RankingDto,
        StoryNumberDto,
        StoryNumberListDto,
        AdminStoryDto,
        AdminCommentDto,
        AdminOverviewDto,
        HideRequest,
        HiddenDto
    ))
)]
struct ApiDoc;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <ApiDoc as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "demo-community",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["community.invalid", "comment.not_found", "rating.own_story"],
        background: &[],
    }
}
