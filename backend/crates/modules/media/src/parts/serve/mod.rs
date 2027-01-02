//! `serve` part (MD-01): `GET /media/v/…` outside `/api/v1`, the file
//! job of `block` and `unblock`, and the daily clean-up
//! `media.orphans`.
//!
//! Only the sizes of a ready picture leave the store, under a closed
//! path: anything else below `/media/` is the same 404 and the store
//! is not asked. A blocked hash answers 410 from the commit of the
//! block on, although its files may still be there.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::any;
use kernel::AppError;
use platform::http::{error_response, request_id};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::ports::ObjectKey;
use platform::{AppState, ModuleDef};
use serde_json::Value;
use sqlx::Connection as _;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::{
    FILES_JOB, ORPHANS_JOB, SIZES, acquire_failed, app_error, db_err, hex, lock_hash,
};

/// Everything below `/media/`, added to the outer router. The sizes
/// stand outside `/api/v1` and outside the API document.
pub fn files(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/media", any(serve_file))
        .route("/media/{*path}", any(serve_file))
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

fn refused(error: &AppError, request: &Request) -> Response {
    let mut answer = error_response(error, &request_id(request.extensions()));
    answer
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}

fn not_found(request: &Request) -> Response {
    refused(&app_error("media.not_found", 404), request)
}

/// The hash and size of a closed path, or nothing: exactly
/// `/media/v/<64 lower-case hex>/<size>.webp` with a size this module
/// makes. Everything else is refused without asking the store.
fn closed_path(path: &str) -> Option<(&str, &'static str)> {
    let rest = path.strip_prefix("/media/v/")?;
    let (hash, file) = rest.split_once('/')?;
    let size = SIZES
        .iter()
        .find(|size| file == format!("{size}.webp"))
        .copied()?;
    let hash_is_hex = hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    hash_is_hex.then_some((hash, size))
}

fn sha_of(hash: &str) -> Vec<u8> {
    (0..32)
        .map(|at| u8::from_str_radix(&hash[at * 2..at * 2 + 2], 16).expect("hex was checked"))
        .collect()
}

/// `If-None-Match` knows lists, `W/` and `*`.
fn none_match(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate == etag || candidate.strip_prefix("W/") == Some(etag)
        })
}

async fn serve_file(State(state): State<AppState>, request: Request) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return not_found(&request);
    }
    let Some((hash, size)) = closed_path(request.uri().path()) else {
        return not_found(&request);
    };
    let sha256 = sha_of(hash);
    let mut conn = match state.db.acquire().await {
        Ok(conn) => conn,
        Err(error) => return refused(&acquire_failed(&error), &request),
    };
    let found: Result<(bool, bool), AppError> = sqlx::query_as(
        "select
             exists (select 1 from media.blocked_hashes where sha256 = $1),
             exists (select 1 from media.media
                     where sha256 = $1 and state = 'ready'
                       and variants ->> $2 = $3)",
    )
    .bind(&sha256)
    .bind(size)
    .bind(format!("/media/v/{hash}/{size}.webp"))
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err);
    let (blocked, ready) = match found {
        Ok(found) => found,
        Err(error) => return refused(&error, &request),
    };
    if blocked {
        return refused(&app_error("media.blocked", 410), &request);
    }
    if !ready {
        return not_found(&request);
    }
    let etag = format!("\"{hash}-{size}\"");
    if none_match(request.headers(), &etag) {
        let mut answer = Response::new(Body::empty());
        *answer.status_mut() = StatusCode::NOT_MODIFIED;
        let headers = answer.headers_mut();
        headers.insert(
            header::ETAG,
            HeaderValue::from_str(&etag).expect("an etag is a header value"),
        );
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        return answer;
    }
    let key = ObjectKey::parse(&format!("v/{hash}/{size}.webp"))
        .expect("the closed path is a key of the store");
    let bytes = match state.ports.store.get(&key).await {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return not_found(&request),
        Err(error) => {
            let error = AppError {
                source: Some(anyhow::Error::from(error)),
                ..app_error("server.not_ready", 503)
            };
            return refused(&error, &request);
        }
    };
    let head = request.method() == Method::HEAD;
    let length = bytes.len();
    let mut answer = Response::new(if head {
        Body::empty()
    } else {
        Body::from(bytes)
    });
    let headers = answer.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/webp"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("inline"),
    );
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("an etag is a header value"),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&length.to_string()).expect("digits are a header value"),
    );
    answer
}

fn files_job(
    job: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(crate::parts::process::reconcile_files(job, payload))
}

// ---------------------------------------------------------------------------------------
// The clean-up

fn retry(error: AppError) -> JobError {
    JobError::from(error)
}

struct KeptRow {
    id: Uuid,
    state: String,
    updated_at: OffsetDateTime,
}

/// One hash of the clean-up, under its lock: while it is being
/// deleted, every other hash can still be attached and then stays,
/// and whoever attaches or sends this one again waits or is refused.
/// Killed at any moment, the next run finishes the work: the rows go
/// only with the files, in one transaction.
async fn clean_hash(
    job: &JobContext,
    sha256: &[u8],
    week_ago: OffsetDateTime,
    day_ago: OffsetDateTime,
) -> Result<(), JobError> {
    #[derive(sqlx::FromRow)]
    struct Found {
        id: Uuid,
        state: String,
        updated_at: OffsetDateTime,
    }
    let mut conn = job.db.acquire().await.map_err(retry)?;
    let mut tx = conn.begin().await.map_err(|e| retry(db_err(e)))?;
    lock_hash(&mut tx, sha256).await.map_err(retry)?;
    let blocked: bool =
        sqlx::query_scalar("select exists (select 1 from media.blocked_hashes where sha256 = $1)")
            .bind(sha256)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| retry(db_err(e)))?;
    if blocked {
        return Ok(());
    }
    let rows: Vec<KeptRow> = sqlx::query_as::<_, Found>(
        "select id, state, updated_at from media.media where sha256 = $1 order by id",
    )
    .bind(sha256)
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| retry(db_err(e)))?
    .into_iter()
    .map(|found| KeptRow {
        id: found.id,
        state: found.state,
        updated_at: found.updated_at,
    })
    .collect();
    let used: bool = sqlx::query_scalar(
        "select exists (select 1 from media.media_refs r
                        join media.media m on m.id = r.media_id
                        where m.sha256 = $1)",
    )
    .bind(sha256)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| retry(db_err(e)))?;

    // An upload that died more than a day ago goes, and does not make
    // its hash young. Exactly a day is not more.
    let crashed: Vec<Uuid> = rows
        .iter()
        .filter(|row| row.state == "uploading" && row.updated_at < day_ago)
        .map(|row| row.id)
        .collect();
    let settled: Vec<&KeptRow> = rows.iter().filter(|row| row.state != "uploading").collect();
    let youngest_settled = settled.iter().map(|row| row.updated_at).max();
    // Rows and files of a hash go together when nothing uses it and
    // its youngest settled row is more than 7 days old; exactly 7
    // days is not. A hash of crashed uploads alone goes the same way.
    let whole = match (used, youngest_settled) {
        (false, Some(youngest)) => youngest < week_ago,
        (false, None) => crashed.len() == rows.len(),
        (true, _) => false,
    };
    let going: Vec<Uuid> = if whole {
        rows.iter()
            .filter(|row| row.state != "uploading" || crashed.contains(&row.id))
            .map(|row| row.id)
            .collect()
    } else {
        crashed
    };
    if going.is_empty() {
        return Ok(());
    }
    if whole {
        let hash = hex(sha256);
        let mut keys: Vec<String> = SIZES
            .iter()
            .map(|size| format!("v/{hash}/{size}.webp"))
            .collect();
        keys.push(format!("orig/{hash}"));
        for key in keys {
            let key =
                ObjectKey::parse(&key).map_err(|e| JobError::Permanent(anyhow::Error::from(e)))?;
            job.ports
                .store
                .delete(&key)
                .await
                .map_err(|e| JobError::Retry(anyhow::Error::from(e)))?;
        }
    }
    sqlx::query("delete from media.media_refs where media_id = any($1)")
        .bind(&going)
        .execute(&mut *tx)
        .await
        .map_err(|e| retry(db_err(e)))?;
    sqlx::query("delete from media.media where id = any($1)")
        .bind(&going)
        .execute(&mut *tx)
        .await
        .map_err(|e| retry(db_err(e)))?;
    tx.commit().await.map_err(|e| retry(db_err(e)))
}

/// `media.orphans`, every 24 hours: first the hashes that could go,
/// then one hash after the other, each judged again under its lock.
async fn orphans(job: JobContext, _payload: Value) -> Result<(), JobError> {
    let now = job.clock.now().as_offset();
    let week_ago = now - time::Duration::days(7);
    let day_ago = now - time::Duration::days(1);
    let hashes: Vec<Vec<u8>> = {
        let mut conn = job.db.acquire().await.map_err(retry)?;
        sqlx::query_scalar(
            "select distinct m.sha256 from media.media m
             where not exists (select 1 from media.blocked_hashes b where b.sha256 = m.sha256)
               and (m.updated_at < $1 or (m.state = 'uploading' and m.updated_at < $2))
             order by m.sha256",
        )
        .bind(week_ago)
        .bind(day_ago)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| retry(db_err(e)))?
    };
    for sha256 in hashes {
        clean_hash(&job, &sha256, week_ago, day_ago).await?;
    }
    Ok(())
}

fn orphans_job(
    job: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(orphans(job, payload))
}

const JOBS: &[JobHandlerDef] = &[
    JobHandlerDef {
        kind: FILES_JOB,
        handler: files_job,
        timeout: Duration::from_secs(30),
    },
    JobHandlerDef {
        kind: ORPHANS_JOB,
        handler: orphans_job,
        timeout: Duration::from_secs(600),
    },
];

const SCHEDULES: &[ScheduleDef] = &[ScheduleDef {
    kind: ORPHANS_JOB,
    every: Some(Duration::from_hours(24)),
    cron_utc: None,
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "media",
        routes,
        // `/media/` stands outside `/api/v1` and is not in the document.
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: &[],
        schedules: SCHEDULES,
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::routing::get;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::HashMap;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// This part declares no route yet: it must keep the routes already
    /// registered and declare none in `OpenAPI`. A later module replaces
    /// only its own lines here.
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
        let app = routes(Router::new().route("/probe", get(|| async { StatusCode::OK })))
            .with_state(state);
        let request = Request::builder()
            .uri("/probe")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
        let document = serde_json::to_value((def().openapi)()).unwrap();
        assert!(
            document["paths"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
    }
}
