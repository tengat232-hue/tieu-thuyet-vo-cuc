//! Reference for the MD-01 pack, part `serve`. Never merged.
#![allow(clippy::pedantic)]

use std::pin::Pin;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::AppError;
use platform::http::{error_response, request_id};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::ports::ObjectKey;
use platform::{AppState, ModuleDef};
use serde_json::Value;
use sqlx::Connection as _;

use crate::api::{db_err, hex, lock, refusal};
use crate::parts::process::{delete_sizes, key, later};

pub const ORPHANS: &str = "media.orphans";
const DAY: Duration = Duration::from_secs(86_400);
const WEEK: Duration = Duration::from_secs(7 * 86_400);

/// Everything below `/media/`, outside `/api/v1`.
pub fn files(router: Router<AppState>) -> Router<AppState> {
    router.route("/media/{*path}", get(picture))
}

async fn picture(State(state): State<AppState>, request: Request) -> Response {
    match find(&state, request.uri().path(), request.headers()).await {
        Ok(answer) => answer,
        Err(error) => {
            let mut answer = error_response(&error, &request_id(request.extensions()));
            let never = HeaderValue::from_static("no-store");
            answer.headers_mut().insert(header::CACHE_CONTROL, never);
            answer
        }
    }
}

async fn find(state: &AppState, path: &str, asked: &HeaderMap) -> Result<Response, AppError> {
    let unknown = || AppError::not_found("media.not_found");
    // The path as it was sent: whatever is encoded is no key.
    let key = path.strip_prefix("/media/").unwrap_or_default();
    let key = ObjectKey::parse(key).map_err(|_| unknown())?;
    if key.as_str().starts_with("orig/") {
        let file = state.ports.store.get(&key).await;
        let file = file.map_err(|_| refusal(503, "server.not_ready"))?;
        return Ok(file.ok_or_else(unknown)?.into_response());
    }
    let mut parts = key.as_str().split('/');
    let (Some("v"), Some(hash), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(unknown());
    };
    let mut conn = state.db.acquire().await?;
    let (blocked, sizes): (bool, Option<Value>) = sqlx::query_as(
        "select exists (select 1 from media.blocked_hashes where sha256 = decode($1, 'hex')),
                (select variants from media.media
                 where sha256 = decode($1, 'hex') and state = 'ready' limit 1)",
    )
    .bind(hash)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    drop(conn);
    if blocked {
        return Err(refusal(410, "media.blocked"));
    }
    let sizes = sizes.unwrap_or_default();
    let is_size = |s: &serde_json::Map<String, Value>| s.values().any(|v| v["key"] == name);
    if !sizes.as_object().is_some_and(is_size) {
        return Err(unknown());
    }
    let etag = format!("\"{}-{}\"", &hash[..32], name.trim_end_matches(".webp"));
    let head = [
        (header::ETAG, etag.as_str()),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
    ];
    let known = asked.get(header::IF_NONE_MATCH);
    let is_known = |tag: &str| {
        let tag = tag.trim();
        tag == "*" || tag.trim_start_matches("W/") == etag
    };
    if known.is_some_and(|k| k.to_str().unwrap_or_default().split(',').any(is_known)) {
        return Ok((StatusCode::NOT_MODIFIED, head).into_response());
    }
    let file = state.ports.store.get(&key).await.map_err(|error| {
        tracing::error!(%error, "a picture could not be read");
        refusal(503, "server.not_ready")
    })?;
    let file = file.ok_or_else(unknown)?;
    let fixed = [
        (header::CONTENT_TYPE, "image/webp"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
        (header::CONTENT_DISPOSITION, "inline"),
    ];
    Ok((head, fixed, file).into_response())
}

/// Old, not used and not blocked; with a hash only that one. A row of an upload that died
/// does not make its hash young.
const ORPHANED: &str = "select m.sha256 from media.media m
     where ($3::bytea is null or m.sha256 = $3)
     group by m.sha256
     having coalesce(max(m.created_at) filter (where m.state <> 'uploading' or m.created_at >= $2),
                     '-infinity') < $1
        and not exists (select 1 from media.media o join media.media_refs r on r.media_id = o.id
                        where o.sha256 = m.sha256)
        and not exists (select 1 from media.blocked_hashes b where b.sha256 = m.sha256)";

pub async fn orphans(job: &JobContext) -> Result<(), JobError> {
    let now = job.clock.now().as_offset();
    let (week, day) = (now - WEEK, now - DAY);
    let mut conn = job.db.acquire().await.map_err(later)?;
    let found: Vec<Vec<u8>> = sqlx::query_scalar(ORPHANED)
        .bind(week)
        .bind(day)
        .bind(None::<Vec<u8>>)
        .fetch_all(&mut *conn)
        .await
        .map_err(later)?;
    for sha256 in found {
        let mut tx = conn.begin().await.map_err(later)?;
        lock(&mut tx, &sha256).await.map_err(later)?;
        // Somebody may have used or sent it since the list was made.
        let still: Option<Vec<u8>> = sqlx::query_scalar(ORPHANED)
            .bind(week)
            .bind(day)
            .bind(&sha256)
            .fetch_optional(&mut *tx)
            .await
            .map_err(later)?;
        if still.is_none() {
            continue;
        }
        // The rows go last: a run that is killed here is repeated by the next one.
        delete_sizes(job, &sha256).await?;
        let original = key(&format!("orig/{}", hex(&sha256)))?;
        job.ports.store.delete(&original).await.map_err(later)?;
        sqlx::query("delete from media.media where sha256 = $1")
            .bind(&sha256)
            .execute(&mut *tx)
            .await
            .map_err(later)?;
        tx.commit().await.map_err(later)?;
    }
    // Uploads that died, of pictures that somebody else has as well.
    sqlx::query(
        "delete from media.media m where m.state = 'uploading' and m.updated_at < $1
            and exists (select 1 from media.media o
                        where o.sha256 = m.sha256
                          and (o.state <> 'uploading' or o.updated_at >= $1))
            and not exists (select 1 from media.blocked_hashes b where b.sha256 = m.sha256)",
    )
    .bind(day)
    .execute(&mut *conn)
    .await
    .map_err(later)?;
    Ok(())
}

fn orphans_job(
    job: JobContext,
    _: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move { orphans(&job).await })
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: ORPHANS,
    handler: orphans_job,
    timeout: Duration::from_secs(600),
}];

const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: ORPHANS,
    every: Some(DAY),
    cron_utc: None,
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "media",
        routes,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &[],
        background: &[],
    }
}
