//! `announcement` part: the banner on all pages (ID-03).

use std::collections::BTreeMap;
use std::pin::Pin;
use std::time::Duration;

use axum::extract::{Extension, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use kernel::text::clean_line;
use kernel::{AppError, CacheTag, Capability, Ctx, RequestId, Timestamp};
use platform::access::{Cap, FreshMfa};
use platform::http::{ClientIp, error_response};
use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob, enqueue, enqueue_merged};
use platform::{AppState, ModuleDef};
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;

use crate::api::dto::{AnnouncementDto, PutAnnouncementRequest};
use crate::api::{AuditEntry, db_err, record};
use crate::parts::prefix;

const REFRESH: &str = "governance.refresh_banner";

fn bad(field: &str, why: &'static str) -> AppError {
    let fields = BTreeMap::from([(field.to_owned(), why)]);
    AppError::invalid("governance.bad_announcement", fields)
}

/// A path on our own site, however a browser reads it.
fn is_own_path(link: &str) -> bool {
    link.starts_with('/')
        && !link.starts_with("//")
        && !link.contains([' ', '\\'])
        && !link.contains(char::is_control)
        && (1..=500).contains(&link.chars().count())
}

/// The same banner with a clean text, if it may be shown.
fn checked(
    banner: PutAnnouncementRequest,
    now: Timestamp,
) -> Result<PutAnnouncementRequest, AppError> {
    let text = clean_line(&banner.text, 1..=200).map_err(|_| bad("text", "1 to 200 characters"))?;
    if banner
        .link
        .as_deref()
        .is_some_and(|link| !is_own_path(link))
    {
        return Err(bad("link", "a path on this site"));
    }
    if banner.ends_at <= banner.starts_at {
        return Err(bad("endsAt", "after the start"));
    }
    if banner.ends_at <= now {
        return Err(bad("endsAt", "in the future"));
    }
    Ok(PutAnnouncementRequest { text, ..banner })
}

async fn current(state: &AppState) -> Result<Option<AnnouncementDto>, AppError> {
    let mut conn = state.db.acquire().await?;
    let row: Option<(String, Option<String>, OffsetDateTime)> = sqlx::query_as(
        "select text, link, ends_at from governance.announcements
         where starts_at <= $1 and ends_at > $1 order by id desc limit 1",
    )
    .bind(state.clock.now().as_offset())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(|(text, link, ends_at)| AnnouncementDto {
        text,
        link,
        ends_at: Timestamp::from_offset(ends_at),
    }))
}

type Old = (i64, String, Option<String>, OffsetDateTime, OffsetDateTime);

/// Takes the banner away, and answers with its id and what it said. Whoever changes the
/// banner waits here until the change before has been committed.
async fn take(conn: &mut PgConnection) -> Result<Option<(i64, Value)>, AppError> {
    sqlx::query("select pg_advisory_xact_lock(hashtext('governance.announcements'))")
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let old: Option<Old> = sqlx::query_as(
        "delete from governance.announcements returning id, text, link, starts_at, ends_at",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(old.map(|(id, text, link, starts_at, ends_at)| {
        let starts_at = Timestamp::from_offset(starts_at);
        let ends_at = Timestamp::from_offset(ends_at);
        (id, picture(&text, link.as_deref(), starts_at, ends_at))
    }))
}

fn picture(text: &str, link: Option<&str>, starts_at: Timestamp, ends_at: Timestamp) -> Value {
    json!({ "text": text, "link": link, "startsAt": starts_at, "endsAt": ends_at })
}

/// The audit row, and the job that refreshes the pages now.
async fn tell(
    conn: &mut PgConnection,
    ctx: &Ctx,
    ip: ClientIp,
    action: &'static str,
    id: i64,
    pictures: (Option<Value>, Option<Value>),
) -> Result<(), AppError> {
    let entry = AuditEntry {
        ctx: ctx.clone(),
        action,
        target_type: "announcement",
        target_id: id.to_string(),
        before: pictures.0,
        after: pictures.1,
        reason: None,
        ip_prefix: Some(prefix(ip.0)),
    };
    record(conn, entry).await?;
    enqueue_merged(conn, REFRESH, "announcement", json!({}), ctx.now)
        .await
        .map_err(AppError::internal)
}

async fn put_banner(
    state: &AppState,
    ctx: &Ctx,
    ip: ClientIp,
    body: PutAnnouncementRequest,
) -> Result<(), AppError> {
    let new = checked(body, ctx.now)?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let before = take(&mut tx).await?.map(|old| old.1);
    let id: i64 = sqlx::query_scalar(
        "insert into governance.announcements
             (text, link, starts_at, ends_at, created_by, created_at)
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(&new.text)
    .bind(&new.link)
    .bind(new.starts_at.as_offset())
    .bind(new.ends_at.as_offset())
    .bind(ctx.actor.user_id().map(|id| id.as_uuid()))
    .bind(ctx.now.as_offset())
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    let after = picture(&new.text, new.link.as_deref(), new.starts_at, new.ends_at);
    let pictures = (before, Some(after));
    tell(&mut tx, ctx, ip, "announcement.change", id, pictures).await?;
    // Under one merged key both would run at once.
    for (name, at) in [("start", new.starts_at), ("end", new.ends_at)] {
        let job = NewJob {
            kind: REFRESH,
            run_at: Some(at),
            dedupe_key: Some(format!("announcement:{id}:{name}")),
            ..NewJob::default()
        };
        enqueue(&mut tx, job).await.map_err(AppError::internal)?;
    }
    tx.commit().await.map_err(db_err)
}

async fn remove_banner(state: &AppState, ctx: &Ctx, ip: ClientIp) -> Result<(), AppError> {
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    if let Some((id, before)) = take(&mut tx).await? {
        let pictures = (Some(before), None);
        tell(&mut tx, ctx, ip, "announcement.remove", id, pictures).await?;
    }
    tx.commit().await.map_err(db_err)
}

/// The job. It asks for fresh pages, whatever has become of the banner.
fn refresh(
    ctx: JobContext,
    _: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let tags = [CacheTag::Announcement];
        let asked = ctx.ports.page_revalidator.revalidate(&tags).await;
        asked.map(drop).map_err(|e| JobError::Retry(e.into()))
    })
}

fn done(result: Result<(), AppError>, request_id: &RequestId) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/announcement",
    responses(
        (status = 200, description = "The active announcement", body = AnnouncementDto),
        (status = 204, description = "No announcement is active")
    )
)]
pub async fn get_announcement(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Response {
    let mut answer = match current(&state).await {
        Ok(Some(banner)) => Json(banner).into_response(),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => return error_response(&error, &request_id),
    };
    let minute = HeaderValue::from_static("public, s-maxage=60, stale-while-revalidate=300");
    answer.headers_mut().insert(header::CACHE_CONTROL, minute);
    answer
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/announcement",
    request_body = PutAnnouncementRequest,
    responses((status = 204, description = "Announcement set"))
)]
pub async fn put_announcement(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::AnnouncementManage as u8 }>,
    _: FreshMfa,
    Extension(ip): Extension<ClientIp>,
    Json(body): Json<PutAnnouncementRequest>,
) -> Response {
    let result = put_banner(&state, &actor.ctx, ip, body).await;
    done(result, &actor.ctx.request_id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/admin/announcement",
    responses((status = 204, description = "Announcement taken down"))
)]
pub async fn delete_announcement(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::AnnouncementManage as u8 }>,
    _: FreshMfa,
    Extension(ip): Extension<ClientIp>,
) -> Response {
    let result = remove_banner(&state, &actor.ctx, ip).await;
    done(result, &actor.ctx.request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(get_announcement, put_announcement, delete_announcement),
    components(schemas(AnnouncementDto, PutAnnouncementRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/announcement", get(get_announcement)).route(
        "/admin/announcement",
        put(put_announcement).delete(delete_announcement),
    )
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

/// The jobs of this part.
const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: REFRESH,
    handler: refresh,
    timeout: Duration::from_secs(30),
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "governance",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    /// The routes of this part in the document.
    #[test]
    fn declares_its_routes() {
        let document = serde_json::to_value(super::openapi()).unwrap();
        let mut declared = Vec::new();
        for (path, item) in document["paths"].as_object().unwrap() {
            for method in item.as_object().unwrap().keys() {
                declared.push((path.as_str(), method.as_str()));
            }
        }
        declared.sort_unstable();
        let mut expected = [
            ("/api/v1/announcement", "get"),
            ("/api/v1/admin/announcement", "put"),
            ("/api/v1/admin/announcement", "delete"),
        ];
        expected.sort_unstable();
        assert_eq!(declared, expected);
    }
}
