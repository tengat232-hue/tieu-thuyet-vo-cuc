//! Reference for the MD-01 pack, part `upload`. Never merged.
#![allow(clippy::pedantic)]

mod quota;

use axum::body::Body;
use axum::extract::{Extension, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use futures::StreamExt;
use governance::api::{SettingKey, setting};
use kernel::{AppError, Capability, RequestId, UserId};
use platform::access::Cap;
use platform::http::error_response;
use platform::ports::{ObjectKey, PortError};
use platform::{AppState, ModuleDef};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::dto::UploadResponse;
use crate::api::{db_err, hex, is_blocked, lock, refusal};
use crate::parts::process::{picture::kind, queue};

const LARGEST: usize = 5 * 1_048_576;

fn invalid() -> AppError {
    refusal(422, "media.upload_invalid")
}

/// What the head says: the length and the hash.
fn head(request: &Request) -> Result<(usize, String), AppError> {
    let query = request.uri().query().unwrap_or_default();
    if !query.split('&').any(|part| part == "purpose=cover") {
        return Err(refusal(422, "media.purpose_invalid"));
    }
    let text = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    let length = text("content-length").ok_or_else(invalid)?;
    if length.is_empty() || !length.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let length = length.parse().unwrap_or(usize::MAX);
    if length > LARGEST {
        return Err(refusal(413, "media.too_large"));
    }
    let hash = text("x-content-sha256").ok_or_else(invalid)?;
    let is_hash = hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if length == 0 || !is_hash {
        return Err(invalid());
    }
    Ok((length, hash.to_owned()))
}

/// The browser knows what it sends.
fn says_picture(request: &Request) -> bool {
    let says = request.headers().get(header::CONTENT_TYPE);
    let says = says.and_then(|v| v.to_str().ok()).unwrap_or_default();
    ["image/jpeg", "image/png", "image/webp"].contains(&says)
}

async fn body(body: Body, length: usize, trusted: bool) -> Result<Vec<u8>, AppError> {
    let mut parts = body.into_data_stream();
    let mut file = Vec::new();
    while let Some(part) = parts.next().await {
        let part = part.map_err(|_| invalid())?;
        if file.len() + part.len() > length {
            return Err(invalid());
        }
        let was_short = file.len() < 12;
        file.extend_from_slice(&part);
        if was_short && file.len() >= 12 && !trusted && kind(&file).is_none() {
            return Err(refusal(422, "media.bad_type"));
        }
    }
    if !file.is_empty() && !trusted && kind(&file).is_none() {
        return Err(refusal(422, "media.bad_type"));
    }
    if file.len() != length {
        return Err(invalid());
    }
    Ok(file)
}

/// The row comes first, so a crash never leaves a file that nobody knows.
async fn reserve(
    state: &AppState,
    user: UserId,
    sha256: &[u8],
    length: usize,
) -> Result<Uuid, AppError> {
    let id = Uuid::now_v7();
    let mut tx = state.db.pool().begin().await.map_err(db_err)?;
    // One upload of an account at a time, so two cannot both take the last place.
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('upload ' || $1::text, 0))")
        .bind(user.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    lock(&mut tx, sha256).await.map_err(db_err)?;
    if is_blocked(&mut tx, sha256).await? {
        return Err(refusal(422, "media.blocked"));
    }
    quota::room(&mut tx, length as i64).await?;
    sqlx::query(
        "insert into media.media
             (id, owner_id, purpose, state, sha256, original_key, bytes, created_at, updated_at)
         values ($1, $2, 'cover', 'uploading', $3, $4, $5, $6, $6)",
    )
    .bind(id)
    .bind(user.as_uuid())
    .bind(sha256)
    .bind(format!("orig/{}", hex(sha256)))
    .bind(length as i64)
    .bind(state.clock.now().as_offset())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(id)
}

async fn keep(state: &AppState, user: UserId, file: Vec<u8>, hash: &str) -> Result<Uuid, AppError> {
    let sha256 = Sha256::digest(&file).to_vec();
    if hex(&sha256) != hash {
        return Err(invalid());
    }
    let id = reserve(state, user, &sha256, file.len()).await?;
    let key = ObjectKey::parse(&format!("orig/{hash}"));
    let key = key.map_err(|e| AppError::internal(e.into()))?;
    if let Err(error) = state.ports.store.put(&key, file.into()).await {
        sqlx::query("delete from media.media where id = $1")
            .bind(id)
            .execute(state.db.pool())
            .await
            .map_err(db_err)?;
        return Err(match error {
            PortError::StorageFull => refusal(503, "media.storage_full"),
            _ => refusal(503, "server.not_ready"),
        });
    }
    let mut tx = state.db.pool().begin().await.map_err(db_err)?;
    let done = sqlx::query("update media.media set state = 'uploaded' where id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    if done.rows_affected() == 0 {
        return Err(refusal(503, "server.not_ready"));
    }
    queue(&mut tx, id, false).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(id)
}

/// The two quotas, before the body is read. `Err` holds the seconds to wait, if that helps.
async fn admit(
    state: &AppState,
    user: UserId,
    length: usize,
) -> Result<(), (AppError, Option<i64>)> {
    let plain = |error: AppError| (error, None);
    let conn = state.db.pool().acquire().await;
    let mut conn = conn.map_err(|e| plain(db_err(e)))?;
    let length = length as i64;
    let largest: i64 = setting(&mut conn, SettingKey::LimitsCoverBytesMax)
        .await
        .map_err(plain)?;
    if length > largest {
        return Err(plain(refusal(413, "media.too_large")));
    }
    quota::room(&mut conn, length).await.map_err(plain)?;
    let day: i64 = setting(&mut conn, SettingKey::LimitsUploadDayBytesMax)
        .await
        .map_err(plain)?;
    quota::take(user, day, state.clock.now())
        .map_err(|wait| (refusal(429, "request.rate_limited"), Some(wait)))
}

#[utoipa::path(
    post,
    path = "/api/v1/media",
    params(
        ("purpose" = String, Query, description = "What the picture is for"),
        ("X-Content-SHA256" = String, Header, description = "SHA-256 of the bytes, hex")
    ),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 202, description = "Upload accepted", body = UploadResponse))
)]
pub async fn upload(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Cap(person): Cap<{ Capability::MediaUpload as u8 }>,
    request: Request,
) -> Response {
    let (length, hash) = match head(&request) {
        Ok(head) => head,
        Err(error) => return error_response(&error, &request_id),
    };
    if let Err((error, wait)) = admit(&state, person.id, length).await {
        let mut answer = error_response(&error, &request_id);
        if let Some(wait) = wait {
            let wait = HeaderValue::from_str(&wait.to_string()).expect("a number");
            answer.headers_mut().insert(header::RETRY_AFTER, wait);
        }
        return answer;
    }
    let trusted = says_picture(&request);
    let kept = match body(request.into_body(), length, trusted).await {
        Ok(file) => keep(&state, person.id, file, &hash).await,
        Err(error) => Err(error),
    };
    match kept {
        Ok(id) => (StatusCode::ACCEPTED, Json(UploadResponse { id })).into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(upload), components(schemas(UploadResponse)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/media", post(upload))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "media",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["media.quota_full", "media.storage_full"],
        background: &[],
    }
}
