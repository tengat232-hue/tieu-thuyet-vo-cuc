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

async fn body(body: Body, length: usize) -> Result<Vec<u8>, AppError> {
    let mut parts = body.into_data_stream();
    let mut file = Vec::new();
    while let Some(part) = parts.next().await {
        let part = part.map_err(|_| invalid())?;
        if file.len() + part.len() > length {
            return Err(invalid());
        }
        let was_short = file.len() < 12;
        file.extend_from_slice(&part);
        if was_short && file.len() >= 12 && kind(&file).is_none() {
            return Err(refusal(422, "media.bad_type"));
        }
    }
    if !file.is_empty() && kind(&file).is_none() {
        return Err(refusal(422, "media.bad_type"));
    }
    if file.len() != length {
        return Err(invalid());
    }
    Ok(file)
}

async fn keep(state: &AppState, user: UserId, file: Vec<u8>, hash: &str) -> Result<Uuid, AppError> {
    let sha256 = Sha256::digest(&file).to_vec();
    if hex(&sha256) != hash {
        return Err(invalid());
    }
    let id = Uuid::now_v7();
    let name = format!("orig/{hash}");
    let mut tx = state.db.pool().begin().await.map_err(db_err)?;
    lock(&mut tx, &sha256).await.map_err(db_err)?;
    if is_blocked(&mut tx, &sha256).await? {
        return Err(refusal(422, "media.blocked"));
    }
    sqlx::query(
        "insert into media.media
             (id, owner_id, purpose, state, sha256, original_key, bytes, created_at, updated_at)
         values ($1, $2, 'cover', 'uploaded', $3, $4, $5, $6, $6)",
    )
    .bind(id)
    .bind(user.as_uuid())
    .bind(&sha256)
    .bind(&name)
    .bind(file.len() as i64)
    .bind(state.clock.now().as_offset())
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    queue(&mut tx, id, false).await?;
    let key = ObjectKey::parse(&name).map_err(|e| AppError::internal(e.into()))?;
    let stored = state.ports.store.put(&key, file.into()).await;
    stored.map_err(|error| match error {
        PortError::StorageFull => refusal(503, "media.storage_full"),
        _ => refusal(503, "server.not_ready"),
    })?;
    tx.commit().await.map_err(db_err)?;
    Ok(id)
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
    if let Err(wait) = quota::take(person.id, length, state.clock.now()) {
        let error = refusal(429, "request.rate_limited");
        let mut answer = error_response(&error, &request_id);
        let wait = HeaderValue::from_str(&wait.to_string()).expect("a number");
        answer.headers_mut().insert(header::RETRY_AFTER, wait);
        return answer;
    }
    let kept = match body(request.into_body(), length).await {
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
        error_codes: &["media.storage_full"],
        background: &[],
    }
}
