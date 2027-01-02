//! Reference for the MD-01 pack, part `process`. Never merged.
#![allow(clippy::pedantic)]

pub mod picture;

use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, MediaId, RequestId, UserId};
use platform::access::Session;
use platform::http::error_response;
use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob, enqueue};
use platform::ports::ObjectKey;
use platform::{AppState, ModuleDef};
use serde_json::{Value, json};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::api::dto::{MediaDto, MediaVariantsDto};
use crate::api::events::MediaProcessedV1;
use crate::api::{db_err, hex, is_blocked, lock, variants};

pub const PROCESS: &str = "media.process";
pub const HIDE: &str = "media.hide";
pub const LIMIT: Duration = Duration::from_secs(20);

pub fn later(error: impl Into<anyhow::Error>) -> JobError {
    JobError::Retry(error.into())
}

pub fn key(name: &str) -> Result<ObjectKey, JobError> {
    ObjectKey::parse(name).map_err(later)
}

pub async fn queue(conn: &mut PgConnection, id: Uuid, again: bool) -> Result<(), AppError> {
    let job = NewJob {
        kind: PROCESS,
        payload: json!({"mediaId": id, "again": again}),
        ..NewJob::default()
    };
    enqueue(conn, job).await.map_err(AppError::internal)?;
    Ok(())
}

pub async fn queue_hide(conn: &mut PgConnection, media: MediaId) -> Result<(), AppError> {
    let job = NewJob {
        kind: HIDE,
        payload: json!({"mediaId": media.as_uuid()}),
        ..NewJob::default()
    };
    enqueue(conn, job).await.map_err(AppError::internal)?;
    Ok(())
}

struct Row {
    id: Uuid,
    owner: Uuid,
    state: String,
    sha256: Vec<u8>,
}

async fn row(job: &JobContext, payload: &Value) -> Result<Option<Row>, JobError> {
    let id = payload["mediaId"].as_str().and_then(|t| t.parse().ok());
    let id: Uuid = id.ok_or_else(|| JobError::Permanent(anyhow!("no mediaId")))?;
    let mut conn = job.db.acquire().await.map_err(later)?;
    let row: Option<(Uuid, String, Vec<u8>)> =
        sqlx::query_as("select owner_id, state, sha256 from media.media where id = $1")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(later)?;
    Ok(row.map(|(owner, state, sha256)| Row {
        id,
        owner,
        state,
        sha256,
    }))
}

pub async fn process(job: &JobContext, payload: &Value, limit: Duration) -> Result<(), JobError> {
    let Some(row) = row(job, payload).await? else {
        return Ok(());
    };
    let again = payload["again"] == true;
    let is_over = ["uploading", "failed"].contains(&row.state.as_str());
    if is_over || (row.state == "ready" && !again) {
        return Ok(());
    }
    let mut conn = job.db.acquire().await.map_err(later)?;
    if is_blocked(&mut conn, &row.sha256).await.map_err(later)? {
        return Ok(());
    }
    drop(conn);
    let original = key(&format!("orig/{}", hex(&row.sha256)))?;
    let file = job.ports.store.get(&original).await.map_err(later)?;
    let file = file.unwrap_or_default();
    let work = tokio::task::spawn_blocking(move || picture::make(&file));
    let made = match tokio::time::timeout(limit, work).await {
        Err(_) => Err("timeout"),
        Ok(Err(_)) => Err("unreadable"),
        Ok(Ok(made)) => made,
    };
    finish(job, &row, made).await
}

async fn finish(
    job: &JobContext,
    row: &Row,
    made: Result<picture::Made, &'static str>,
) -> Result<(), JobError> {
    let mut conn = job.db.acquire().await.map_err(later)?;
    let mut tx = conn.begin().await.map_err(later)?;
    lock(&mut tx, &row.sha256).await.map_err(later)?;
    if is_blocked(&mut tx, &row.sha256).await.map_err(later)? {
        return Ok(());
    }
    let state = match made {
        Err(reason) => {
            sqlx::query("update media.media set state = 'failed', failure = $2 where id = $1")
                .bind(row.id)
                .bind(reason)
                .execute(&mut *tx)
                .await
                .map_err(later)?;
            "failed"
        }
        Ok(made) => {
            let mut names = serde_json::Map::new();
            for ((size, name), file) in picture::NAMES.iter().zip(made.files) {
                let key = key(&format!("v/{}/{name}", hex(&row.sha256)))?;
                job.ports
                    .store
                    .put(&key, file.into())
                    .await
                    .map_err(later)?;
                names.insert((*size).to_owned(), json!({"key": name}));
            }
            sqlx::query(
                "update media.media set state = 'ready', variants = $2, dominant_rgb = $3,
                        width = $4, height = $5 where id = $1",
            )
            .bind(row.id)
            .bind(Value::Object(names))
            .bind(made.colour.to_vec())
            .bind(made.width as i32)
            .bind(made.height as i32)
            .execute(&mut *tx)
            .await
            .map_err(later)?;
            "ready"
        }
    };
    if row.state != "ready" {
        let event = MediaProcessedV1 {
            media_id: MediaId::from_uuid(row.id),
            owner_id: UserId::from_uuid(row.owner),
            state: state.to_owned(),
        };
        platform::emit(&mut tx, &job.registry, &*job.clock, &event)
            .await
            .map_err(later)?;
    }
    tx.commit().await.map_err(later)
}

/// Deletes the sizes of a blocked picture.
pub async fn hide(job: &JobContext, payload: &Value) -> Result<(), JobError> {
    let Some(row) = row(job, payload).await? else {
        return Ok(());
    };
    let mut conn = job.db.acquire().await.map_err(later)?;
    let mut tx = conn.begin().await.map_err(later)?;
    lock(&mut tx, &row.sha256).await.map_err(later)?;
    if is_blocked(&mut tx, &row.sha256).await.map_err(later)? {
        delete_sizes(job, &row.sha256).await?;
    }
    tx.commit().await.map_err(later)
}

pub async fn delete_sizes(job: &JobContext, sha256: &[u8]) -> Result<(), JobError> {
    let store = &job.ports.store;
    let sizes = store.list(&format!("v/{}/", hex(sha256))).await;
    for key in sizes.map_err(later)? {
        store.delete(&key).await.map_err(later)?;
    }
    Ok(())
}

type Work = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>>;

fn process_job(job: JobContext, payload: Value) -> Work {
    Box::pin(async move { process(&job, &payload, LIMIT).await })
}

fn hide_job(job: JobContext, payload: Value) -> Work {
    Box::pin(async move { hide(&job, &payload).await })
}

async fn look(state: &AppState, user: UserId, id: &str) -> Result<MediaDto, AppError> {
    let unknown = || AppError::not_found("media.not_found");
    let id = Uuid::parse_str(id).map_err(|_| unknown())?;
    let mut conn = state.db.acquire().await?;
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("select state, failure from media.media where id = $1 and owner_id = $2")
            .bind(id)
            .bind(user.as_uuid())
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
    let (state, failure) = row.ok_or_else(unknown)?;
    let mut sizes = Vec::new();
    if state == "ready" {
        sizes = variants(&mut conn, &[MediaId::from_uuid(id)]).await?;
    }
    Ok(MediaDto {
        id,
        state,
        failure,
        variants: sizes.pop().map(|v| MediaVariantsDto {
            s: v.s,
            m: v.m,
            l: v.l,
            og: v.og,
            dominant_color: v.dominant_color,
        }),
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/media/{id}",
    params(("id" = String, Path, description = "Media id")),
    responses((status = 200, description = "State of the picture", body = MediaDto))
)]
pub async fn get_media(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Path(id): Path<String>,
) -> Response {
    match look(&state, person.id, &id).await {
        Ok(found) => Json(found).into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_media), components(schemas(MediaDto, MediaVariantsDto)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/media/{id}", get(get_media))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

const JOBS: &[JobHandlerDef] = &[
    JobHandlerDef {
        kind: PROCESS,
        handler: process_job,
        timeout: Duration::from_secs(40),
    },
    JobHandlerDef {
        kind: HIDE,
        handler: hide_job,
        timeout: Duration::from_secs(40),
    },
];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "media",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}
