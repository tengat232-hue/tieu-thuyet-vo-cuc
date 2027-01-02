//! `inbox` part (NT-01): the list, the number of the bell, marking as
//! read, and the daily cleanup.

mod lines;

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::{AppError, Cursor, RequestId, Timestamp, UserId};
use platform::access::Session;
use platform::http::error_response;
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef};
use uuid::Uuid;

use crate::api::db_err;
use crate::api::dto::{
    NoticeDto, NoticeKindDto, NoticePageDto, ReadNotificationsRequest, UnreadCountDto,
};
use crate::jobs::Work;

const CLEANUP: &str = "notify.cleanup";
/// Rows that one transaction of the cleanup removes.
const SWEEP: i64 = 1_000;
const DAYS_KEPT: time::Duration = time::Duration::days(90);
const MAX_IDS: usize = 100;

fn refusal(code: &'static str, field: &str, word: &'static str) -> AppError {
    AppError::invalid(code, BTreeMap::from([(field.to_owned(), word)]))
}

fn limit_of(raw: Option<&str>) -> Result<usize, AppError> {
    let refused = |word| refusal("notice.bad_filter", "limit", word);
    let Some(raw) = raw else {
        return Ok(20);
    };
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(refused("invalid"));
    }
    // Digits only, so a failure means that the number is too long.
    match raw.parse::<usize>() {
        Ok(0) => Err(refused("too_small")),
        Ok(limit) if limit <= 50 => Ok(limit),
        _ => Err(refused("too_large")),
    }
}

async fn page(
    state: &AppState,
    user: UserId,
    query: &HashMap<String, String>,
) -> Result<NoticePageDto, AppError> {
    let limit = limit_of(query.get("limit").map(String::as_str))?;
    let after: Option<(Timestamp, Uuid)> = query
        .get("cursor")
        .map(|raw| Cursor::from_raw(raw).decode())
        .transpose()?;
    let (at, id) = after.unzip();
    let mut conn = state.db.acquire().await?;
    let mut rows: Vec<lines::Row> = sqlx::query_as(
        "select id, kind, payload, created_at, read_at is not null as read \
         from notify.notifications \
         where user_id = $1 and ($2::timestamptz is null or (created_at, id) < ($2, $3)) \
         order by created_at desc, id desc limit $4",
    )
    .bind(user.as_uuid())
    .bind(at.map(|at| at.as_offset()))
    .bind(id)
    .bind(i64::try_from(limit + 1).unwrap_or(i64::MAX))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next_cursor = rows.last().filter(|_| more).map(|row| {
        let place = (Timestamp::from_offset(row.created_at), row.id);
        Cursor::encode(&place).as_str().to_owned()
    });
    Ok(NoticePageDto {
        items: lines::shown(&mut conn, user, &rows).await?,
        next_cursor,
    })
}

fn bell_key(user: UserId) -> String {
    format!("notify:unread:{user}")
}

async fn count_unread(state: &AppState, user: UserId) -> Result<u32, AppError> {
    let mut conn = state.db.acquire().await?;
    let count: i64 = sqlx::query_scalar(
        "select count(*) from (select 1 from notify.notifications \
                               where user_id = $1 and read_at is null limit 99) as unread",
    )
    .bind(user.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(u32::try_from(count).unwrap_or(99))
}

enum Marked {
    These(Vec<Uuid>),
    UpTo(Uuid),
}

fn marked(body: &[u8]) -> Result<Marked, AppError> {
    let refused = |field, word| Err(refusal("notice.bad_request", field, word));
    let Ok(request) = serde_json::from_slice::<ReadNotificationsRequest>(body) else {
        return refused("body", "invalid");
    };
    match (request.ids, request.up_to) {
        (_, Some(id)) => Ok(Marked::UpTo(id)),
        (Some(ids), None) if ids.len() > MAX_IDS => refused("ids", "too_many"),
        (Some(ids), None) if !ids.is_empty() => Ok(Marked::These(ids)),
        (_, None) => refused("ids", "required"),
    }
}

async fn mark(
    state: &AppState,
    user: UserId,
    now: Timestamp,
    marked: Marked,
) -> Result<(), AppError> {
    let mut conn = state.db.acquire().await?;
    let statement = match marked {
        Marked::These(ids) => sqlx::query(
            "update notify.notifications set read_at = $2 \
             where user_id = $1 and read_at is null and id = any($3)",
        )
        .bind(user.as_uuid())
        .bind(now.as_offset())
        .bind(ids),
        // The line must be the reader's own: no row, no limit, no change.
        Marked::UpTo(id) => sqlx::query(
            "update notify.notifications set read_at = $2 \
             where user_id = $1 and read_at is null \
               and exists (select 1 from notify.notifications where id = $3 and user_id = $1)",
        )
        .bind(user.as_uuid())
        .bind(now.as_offset())
        .bind(id),
    };
    statement.execute(&mut *conn).await.map_err(db_err)?;
    // After the commit: before it, a request beside this one would keep
    // the old number again.
    platform::cache().invalidate(&bell_key(user));
    Ok(())
}

fn cleanup(ctx: JobContext, _: serde_json::Value) -> Work {
    Box::pin(async move {
        let limit = ctx.clock.now().as_offset() - DAYS_KEPT;
        let mut conn = ctx.db.acquire().await?;
        let mut conn = sqlx::Connection::begin(&mut *conn).await.map_err(db_err)?;
        loop {
            let gone = sqlx::query(
                "delete from notify.notifications where id in \
                 (select id from notify.notifications where created_at < $1 limit $2)",
            )
            .bind(limit)
            .bind(SWEEP)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
            if gone.rows_affected() == 0 {
                conn.commit().await.map_err(db_err)?;
                return Ok::<(), JobError>(());
            }
        }
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/me/notifications",
    params(("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "The notices", body = NoticePageDto))
)]
pub async fn notifications(
    State(state): State<AppState>,
    Session(actor): Session,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match page(&state, actor.id, &query).await {
        Ok(page) => Json(page).into_response(),
        Err(e) => error_response(&e, &request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/me/notifications/unread-count",
    responses((status = 200, description = "At most 99", body = UnreadCountDto))
)]
pub async fn unread_count(
    State(state): State<AppState>,
    Session(actor): Session,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let kept = platform::cache()
        .get_or_load(&bell_key(actor.id), Duration::from_secs(15), || {
            count_unread(&state, actor.id)
        })
        .await;
    match kept {
        Ok(count) => Json(UnreadCountDto { count: *count }).into_response(),
        Err(e) => error_response(&e, &request_id),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/me/notifications/read",
    request_body = ReadNotificationsRequest,
    responses((status = 204, description = "Marked read"))
)]
pub async fn read_notifications(
    State(state): State<AppState>,
    Session(actor): Session,
    Extension(request_id): Extension<RequestId>,
    body: Bytes,
) -> Response {
    let done = match marked(&body) {
        Ok(which) => mark(&state, actor.id, actor.ctx.now, which).await,
        Err(e) => Err(e),
    };
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => error_response(&e, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(notifications, unread_count, read_notifications),
    components(schemas(
        NoticePageDto,
        NoticeDto,
        NoticeKindDto,
        UnreadCountDto,
        ReadNotificationsRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/notifications", get(notifications))
        .route("/me/notifications/unread-count", get(unread_count))
        .route("/me/notifications/read", post(read_notifications))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "notify",
        routes,
        openapi,
        jobs: &[JobHandlerDef {
            kind: CLEANUP,
            handler: cleanup,
            timeout: Duration::from_secs(300),
        }],
        subscriptions: &[],
        schedules: &[ScheduleDef {
            kind: CLEANUP,
            every: None,
            cron_utc: Some("10 20 * * *"),
        }],
        error_codes: &["notice.bad_request", "notice.bad_filter"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("GET", "/api/v1/me/notifications");
        t.documented("GET", "/api/v1/me/notifications/unread-count");
        t.documented("POST", "/api/v1/me/notifications/read");
    }
}
