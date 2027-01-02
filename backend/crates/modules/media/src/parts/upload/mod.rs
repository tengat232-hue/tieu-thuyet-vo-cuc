//! `upload` part (MD-01): `POST /media?purpose=cover`, raw bytes.
//!
//! The order of the refusals is pinned by the spec: who may send, the
//! purpose, the announced length, the head, the total quota, the day
//! quota, then the first bytes, the length and hash of what came, and
//! blocked content last. Everything before the day quota is judged
//! without reading the body, and no connection is held while it is read.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Mutex;

use axum::Json;
use axum::Router;
use axum::body::{Body, Bytes, HttpBody as _};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use governance::api::{SettingKey, setting};
use kernel::{AppError, Capability, RequestId, Timestamp, UserId};
use platform::access::Cap;
use platform::http::{error_response, request_id};
use platform::jobs::{NewJob, enqueue};
use platform::ports::{ObjectKey, PortError};
use platform::{AppState, ModuleDef};
use sha2::{Digest, Sha256};
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::api::dto::UploadResponse;
use crate::api::{PROCESS_JOB, acquire_failed, app_error, db_err, lock_account, lock_hash};

/// The day quota in scaled tokens: one byte is this many tokens, so the
/// refill of a day is exact to the byte and to the second (GCRA with a
/// burst of one whole day, counted in bytes).
const SCALE: i128 = 86_400 * 1_000_000_000;

#[derive(Clone, Copy)]
struct Bucket {
    /// Tokens left, in bytes times [`SCALE`], at `at`.
    tokens: i128,
    at: Timestamp,
}

static DAY: Mutex<Option<HashMap<UserId, Bucket>>> = Mutex::new(None);

/// Charge `bytes` to the day of this account. `Err` is the `Retry-After`
/// of the refusal: the first whole second at which the same upload is
/// let in. A refused upload costs nothing; a let-in one is never given
/// back, whatever is refused later.
fn charge_day(owner: UserId, bytes: u64, limit: u64, now: Timestamp) -> Result<(), u64> {
    let limit = i128::from(limit);
    let cost = i128::from(bytes) * SCALE;
    let mut table = DAY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let table = table.get_or_insert_with(HashMap::new);
    let bucket = table.entry(owner).or_insert(Bucket {
        tokens: limit * SCALE,
        at: now,
    });
    // What came back since the last look, evenly over the day, never
    // more than a whole day. Time that goes backwards gives nothing.
    let passed = (now.as_offset() - bucket.at.as_offset()).whole_nanoseconds();
    if passed > 0 {
        bucket.tokens = (bucket.tokens + limit * passed).min(limit * SCALE);
        bucket.at = now;
    }
    if bucket.tokens >= cost {
        bucket.tokens -= cost;
        return Ok(());
    }
    // The missing bytes come back at `limit` bytes a day.
    let missing = cost - bucket.tokens;
    let per_second = limit * 1_000_000_000;
    let wait = (missing + per_second - 1) / per_second;
    Err(u64::try_from(wait).unwrap_or(u64::MAX))
}

/// The one header of this name, as text. None when it is missing, there
/// twice, or not text.
fn only_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut all = headers.get_all(name).iter();
    let first = all.next()?;
    if all.next().is_some() {
        return None;
    }
    first.to_str().ok()
}

/// `purpose` is exactly `cover`, once.
fn purpose_is_cover(query: Option<&str>) -> bool {
    let mut found = query
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.strip_prefix("purpose="));
    found.next() == Some("cover") && found.next().is_none()
}

/// Digits only, and more than `limit` (however many digits there are).
fn over_limit(text: &str, limit: u64) -> bool {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let digits = text.trim_start_matches('0');
    let limit = limit.to_string();
    match digits.len().cmp(&limit.len()) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Equal => digits > limit.as_str(),
        std::cmp::Ordering::Less => false,
    }
}

/// A length of digits only, at least one byte.
fn length_of(text: Option<&str>) -> Option<u64> {
    let text = text?;
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok().filter(|length| *length > 0)
}

fn hash_is_well_formed(text: Option<&str>) -> bool {
    text.is_some_and(|text| {
        text.len() == 64
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// What the first bytes say. The name and the announced type say nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Magic {
    /// No picture of an accepted kind starts like this.
    Foreign,
    /// It could still become one; more bytes decide.
    Undecided,
    /// JPEG, PNG or WebP, by its first bytes.
    Picture,
}

fn magic(prefix: &[u8]) -> Magic {
    const KINDS: [&[Option<u8>]; 3] = [
        &[Some(0xFF), Some(0xD8), Some(0xFF)],
        &[
            Some(0x89),
            Some(b'P'),
            Some(b'N'),
            Some(b'G'),
            Some(0x0D),
            Some(0x0A),
            Some(0x1A),
            Some(0x0A),
        ],
        &[
            Some(b'R'),
            Some(b'I'),
            Some(b'F'),
            Some(b'F'),
            None,
            None,
            None,
            None,
            Some(b'W'),
            Some(b'E'),
            Some(b'B'),
            Some(b'P'),
        ],
    ];
    let mut undecided = false;
    for kind in KINDS {
        let matches = kind
            .iter()
            .zip(prefix)
            .all(|(want, got)| want.is_none_or(|want| want == *got));
        if matches && prefix.len() >= kind.len() {
            return Magic::Picture;
        }
        undecided |= matches;
    }
    if undecided {
        Magic::Undecided
    } else {
        Magic::Foreign
    }
}

struct Sent {
    bytes: Bytes,
    sha256: [u8; 32],
}

/// Read the whole body: at most one copy of the file. The first bytes
/// are judged before the length and the hash, as the spec orders it.
async fn read_body(mut body: Body, length: u64, claimed: &str) -> Result<Sent, AppError> {
    let invalid = || app_error("media.upload_invalid", 422);
    let mut bytes =
        Vec::with_capacity(usize::try_from(length).unwrap_or(usize::MAX).min(1_048_576));
    let mut prefix: Vec<u8> = Vec::new();
    let mut total: u64 = 0;
    loop {
        let frame = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await;
        let Some(frame) = frame else { break };
        let Ok(frame) = frame else {
            return Err(invalid());
        };
        let Ok(chunk) = frame.into_data() else {
            continue;
        };
        total += chunk.len() as u64;
        prefix.extend_from_slice(&chunk);
        prefix.truncate(12);
        if magic(&prefix) == Magic::Foreign {
            return Err(app_error("media.bad_type", 422));
        }
        // Keep the announced bytes; more than that is refused below,
        // when the whole body has been read and counted. The layers of
        // the server bound how much a body can be and how long it may
        // take, so reading it out costs neither memory nor a connection.
        let room = length.saturating_sub(bytes.len() as u64);
        let keep = usize::try_from(room).unwrap_or(usize::MAX).min(chunk.len());
        bytes.extend_from_slice(&chunk[..keep]);
    }
    if magic(&prefix) == Magic::Foreign || (magic(&prefix) == Magic::Undecided && total == length) {
        return Err(app_error("media.bad_type", 422));
    }
    if total != length {
        return Err(invalid());
    }
    let sha256: [u8; 32] = Sha256::digest(&bytes).into();
    if crate::api::hex(&sha256) != claimed {
        return Err(invalid());
    }
    Ok(Sent {
        bytes: Bytes::from(bytes),
        sha256,
    })
}

/// Stored pictures of this account, in bytes: every row with a file,
/// whatever its state. The same picture twice counts twice.
async fn stored_bytes(conn: &mut PgConnection, owner: UserId) -> Result<i64, AppError> {
    sqlx::query_scalar(
        "select coalesce(sum(bytes), 0)::bigint from media.media
         where owner_id = $1 and original_key is not null",
    )
    .bind(owner.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)
}

fn quota_full(stored: i64, length: u64, limit: u64) -> bool {
    i128::from(stored) + i128::from(length) > i128::from(limit)
}

async fn is_blocked(conn: &mut PgConnection, sha256: &[u8]) -> Result<bool, AppError> {
    sqlx::query_scalar("select exists (select 1 from media.blocked_hashes where sha256 = $1)")
        .bind(sha256)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)
}

/// The limits and the quotas, judged from the head before the body is
/// read, in the order the spec pins. The connection is given back
/// before the first byte is taken.
async fn judge_head(
    state: &AppState,
    owner: UserId,
    length_text: Option<String>,
    hash_text: Option<String>,
    request_id: &RequestId,
) -> Result<(u64, String), Response> {
    let fail = |error: AppError| error_response(&error, request_id);
    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|error| fail(acquire_failed(&error)))?;
    let cover_max: u64 = setting(&mut conn, SettingKey::LimitsCoverBytesMax)
        .await
        .map_err(fail)?;
    if length_text
        .as_deref()
        .is_some_and(|text| over_limit(text, cover_max))
    {
        return Err(fail(app_error("media.too_large", 413)));
    }
    let Some(length) = length_of(length_text.as_deref()) else {
        return Err(fail(app_error("media.upload_invalid", 422)));
    };
    if !hash_is_well_formed(hash_text.as_deref()) {
        return Err(fail(app_error("media.upload_invalid", 422)));
    }
    let total_max: u64 = setting(&mut conn, SettingKey::LimitsUploadTotalBytesMax)
        .await
        .map_err(fail)?;
    if quota_full(
        stored_bytes(&mut conn, owner).await.map_err(fail)?,
        length,
        total_max,
    ) {
        return Err(fail(AppError::conflict("media.quota_full")));
    }
    let day_max: u64 = setting(&mut conn, SettingKey::LimitsUploadDayBytesMax)
        .await
        .map_err(fail)?;
    if let Err(wait) = charge_day(owner, length, day_max, state.clock.now()) {
        let mut answer = fail(app_error("request.rate_limited", 429));
        let value = wait.to_string().parse().expect("digits are a header value");
        answer.headers_mut().insert(header::RETRY_AFTER, value);
        return Err(answer);
    }
    Ok((length, hash_text.expect("checked above")))
}

async fn upload_inner(
    state: AppState,
    owner: UserId,
    request: Request,
    request_id: &RequestId,
) -> Result<Uuid, Response> {
    let fail = |error: AppError| error_response(&error, request_id);
    if !purpose_is_cover(request.uri().query()) {
        return Err(fail(app_error("media.purpose_invalid", 422)));
    }
    let length_text = only_header(request.headers(), header::CONTENT_LENGTH.as_str());
    let hash_text = only_header(request.headers(), "x-content-sha256").map(str::to_owned);
    let length_text = length_text.map(str::to_owned);

    let (length, claimed) = judge_head(&state, owner, length_text, hash_text, request_id).await?;

    let sent = read_body(request.into_body(), length, &claimed)
        .await
        .map_err(fail)?;
    let id = Uuid::now_v7();
    let now = state.clock.now().as_offset();
    let original_key = format!("orig/{claimed}");

    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|error| fail(acquire_failed(&error)))?;
    if is_blocked(&mut conn, &sent.sha256).await.map_err(fail)? {
        return Err(fail(app_error("media.blocked", 422)));
    }
    // The row first, committed, in state `uploading`: a crash after this
    // leaves a row the clean-up knows, never a file nobody knows. The
    // total is asked again under the account lock, so of two uploads at
    // the same moment only one gets the last place.
    let total_max: u64 = setting(&mut conn, SettingKey::LimitsUploadTotalBytesMax)
        .await
        .map_err(fail)?;
    let mut tx = conn.begin().await.map_err(|e| fail(db_err(e)))?;
    lock_account(&mut tx, owner.as_uuid()).await.map_err(fail)?;
    if quota_full(
        stored_bytes(&mut tx, owner).await.map_err(fail)?,
        length,
        total_max,
    ) {
        return Err(fail(AppError::conflict("media.quota_full")));
    }
    sqlx::query(
        "insert into media.media
             (id, owner_id, purpose, state, sha256, original_key, bytes, created_at, updated_at)
         values ($1, $2, 'cover', 'uploading', $3, $4, $5, $6, $6)",
    )
    .bind(id)
    .bind(owner.as_uuid())
    .bind(sent.sha256.as_slice())
    .bind(&original_key)
    .bind(i64::try_from(length).unwrap_or(i64::MAX))
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|e| fail(db_err(e)))?;
    tx.commit().await.map_err(|e| fail(db_err(e)))?;

    // Then the file, under the lock of its hash: the clean-up of the
    // same picture waits, or has already gone and the file is stored
    // anew. Blocked content is asked again under that lock.
    let stored = store_original(&state, &mut conn, id, &original_key, &sent).await;
    match stored {
        Ok(()) => Ok(id),
        Err(error) => {
            // No row stays behind a refused store or a blocked hash.
            let _ = sqlx::query("delete from media.media where id = $1 and state = 'uploading'")
                .bind(id)
                .execute(&mut *conn)
                .await;
            Err(fail(error))
        }
    }
}

/// Put the original and, in the same transaction, mark the row and
/// queue `media.process`.
async fn store_original(
    state: &AppState,
    conn: &mut PgConnection,
    id: Uuid,
    original_key: &str,
    sent: &Sent,
) -> Result<(), AppError> {
    let mut tx = conn.begin().await.map_err(db_err)?;
    lock_hash(&mut tx, &sent.sha256).await?;
    if is_blocked(&mut tx, &sent.sha256).await? {
        return Err(app_error("media.blocked", 422));
    }
    let key =
        ObjectKey::parse(original_key).map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    state
        .ports
        .store
        .put(&key, sent.bytes.clone())
        .await
        .map_err(|e| match e {
            PortError::StorageFull => app_error("media.storage_full", 503),
            other => AppError {
                source: Some(anyhow::Error::from(other)),
                ..app_error("server.not_ready", 503)
            },
        })?;
    sqlx::query("update media.media set state = 'processing' where id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    enqueue(
        &mut tx,
        NewJob {
            kind: PROCESS_JOB,
            payload: serde_json::json!({ "mediaId": id }),
            ..NewJob::default()
        },
    )
    .await
    .map_err(AppError::internal)?;
    tx.commit().await.map_err(db_err)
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
    Cap(person): Cap<{ Capability::MediaUpload as u8 }>,
    request: Request,
) -> Response {
    let request_id = request_id(request.extensions());
    match upload_inner(state, person.id, request, &request_id).await {
        Ok(id) => (StatusCode::ACCEPTED, Json(UploadResponse { id })).into_response(),
        Err(answer) => answer,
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new())
            .layer(axum::Extension(RequestId("cn01-test".to_owned())))
            .with_state(state);
        assert_ne!(
            status(&app, "POST", "/media").await,
            StatusCode::NOT_IMPLEMENTED,
            "POST /api/v1/media"
        );
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/media".to_owned())
            .or_default()
            .insert("post".to_owned());
        assert_eq!(declared, expected);
    }
}
