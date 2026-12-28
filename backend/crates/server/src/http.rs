//! Router assembly and middleware stack (BACKEND section 3).

use std::any::Any;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::FutureExt as _;
use kernel::{AppError, RequestId};
use platform::{AppState, ModuleDef};
use tokio_util::sync::CancellationToken;
use tower_http::compression::CompressionLayer;
use tower_http::limit::RequestBodyLimitLayer;

use crate::error::{envelope, error_response};

/// Moved to `platform` so modules can read it (M0-31 contract); re-exported here so the
/// `server::http::ClientIp` path stays valid.
pub use platform::http::ClientIp;

const BODY_LIMIT: usize = 65_536;

fn valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

async fn health() -> Response {
    Json(serde_json::json!({ "status": "ok" })).into_response()
}

/// What `/ready` last said, for one router: the reason is logged when the
/// state changes, not on every probe (OP-02).
#[derive(Default)]
struct ReadyLog(Mutex<Option<bool>>);

async fn ready(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
    axum::Extension(log): axum::Extension<Arc<ReadyLog>>,
) -> Response {
    match ready_check(&state).await {
        Ok(()) => {
            log.changed(true, "");
            Json(serde_json::json!({ "status": "ok" })).into_response()
        }
        Err(reason) => {
            log.changed(false, &reason);
            envelope(503, "server.not_ready", &request_id)
        }
    }
}

impl ReadyLog {
    fn changed(&self, ready: bool, reason: &str) {
        let mut last = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last == Some(ready) {
            return;
        }
        let was = last.replace(ready);
        drop(last);
        if ready {
            if was == Some(false) {
                tracing::info!("ready again");
            }
        } else {
            tracing::warn!(error = %reason, "not ready");
        }
    }
}

/// `Err` is the reason, for the log; it never reaches the answer.
async fn ready_check(state: &AppState) -> Result<(), String> {
    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|e| format!("{:#}", anyhow::Error::from(e)))?;
    // No pending migrations: every known version is applied.
    let applied: Vec<i64> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| format!("{e}"))?;
    let missing: Vec<String> = crate::KNOWN_MIGRATIONS
        .iter()
        .filter(|v| !applied.contains(v))
        .map(i64::to_string)
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("migrations not applied: {}", missing.join(", ")))
    }
}

fn request_id_from(headers: &HeaderMap) -> RequestId {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| valid_request_id(v))
        .map_or_else(
            || RequestId(uuid::Uuid::now_v7().to_string()),
            |v| RequestId(v.to_owned()),
        )
}

/// The ID that `request_id_middleware` gave this request.
fn request_id_of(request: &Request) -> RequestId {
    request
        .extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId(uuid::Uuid::now_v7().to_string()))
}

async fn request_id_middleware(mut request: Request, next: Next) -> Response {
    let request_id = request_id_from(request.headers());
    request.extensions_mut().insert(request_id.clone());
    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(&request_id.0) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

async fn tracing_middleware(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map_or("<unmatched>", axum::extract::MatchedPath::as_str)
        .to_owned();
    let has_cookie = request.headers().contains_key(header::COOKIE);
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map_or_else(String::new, |r| r.0.clone());
    let response = next.run(request).await;
    tracing::info!(
        request_id = %request_id,
        method = known_method(method.as_str()),
        route = %route,
        status = response.status().as_u16(),
        latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        has_cookie,
        "request"
    );
    response
}

/// The nine standard methods by name; every other one is `<other>`, so a
/// made-up method cannot fill the log (OP-02). Compared exactly.
fn known_method(method: &str) -> &str {
    match method {
        "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "CONNECT" | "OPTIONS" | "TRACE" | "PATCH" => {
            method
        }
        _ => "<other>",
    }
}

async fn client_ip_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let real = request
        .headers()
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<IpAddr>().ok());
    let ip = match (peer, real, state.config.trusted_proxy) {
        (Some(peer_ip), Some(real_ip), Some(trusted)) if peer_ip == trusted => real_ip,
        (Some(peer_ip), _, _) => peer_ip,
        _ => IpAddr::from([127, 0, 0, 1]),
    };
    request.extensions_mut().insert(ClientIp(ip));
    next.run(request).await
}

/// Ends a request after 10 s, or at once when the server closes after the shutdown drain.
async fn timeout_middleware(
    State(closing): State<CancellationToken>,
    request: Request,
    next: Next,
) -> Response {
    let request_id = request_id_of(&request);
    tokio::select! {
        biased;
        () = closing.cancelled() => envelope(503, "server.timeout", &request_id),
        response = next.run(request) => response,
        () = tokio::time::sleep(Duration::from_secs(10)) => {
            envelope(503, "server.timeout", &request_id)
        }
    }
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/json"))
}

/// Gives the envelope to the errors that axum and tower-http answer themselves.
async fn envelope_middleware(request: Request, next: Next) -> Response {
    let request_id = request_id_of(&request);
    let response = next.run(request).await;
    let status = response.status();
    let failed = status.is_client_error() || status.is_server_error();
    if !failed || is_json(response.headers()) {
        return response;
    }
    let code = match status {
        StatusCode::METHOD_NOT_ALLOWED => "server.method_not_allowed",
        StatusCode::PAYLOAD_TOO_LARGE => "server.body_too_large",
        _ => "server.bad_request",
    };
    let (mut parts, _) = response.into_parts();
    // These describe the body that is replaced; the new content type overwrites the old.
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::CONTENT_ENCODING);
    let (json, body) = envelope(status.as_u16(), code, &request_id).into_parts();
    parts.headers.extend(json.headers);
    Response::from_parts(parts, body)
}

/// The text of a panic; `panic!` gives a `&str` or a `String`.
fn panic_text(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&'static str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

async fn panic_middleware(request: Request, next: Next) -> Response {
    let request_id = request_id_of(&request);
    match std::panic::AssertUnwindSafe(next.run(request))
        .catch_unwind()
        .await
    {
        Ok(response) => response,
        Err(panic) => {
            let cause = anyhow::anyhow!("panic: {}", panic_text(&*panic));
            error_response(&AppError::internal(cause), &request_id)
        }
    }
}

async fn not_found(request: Request) -> Response {
    let request_id = request_id_of(&request);
    envelope(404, "server.not_found", &request_id)
}

pub fn build_router(state: AppState, modules: &[ModuleDef], extra: Router<AppState>) -> Router {
    build_closable_router(state, modules, extra, CancellationToken::new())
}

/// Like [`build_router`]; when `closing` is cancelled, open requests end with a 503 and
/// no new one starts, so no handler runs on after the background tasks have stopped.
pub fn build_closable_router(
    state: AppState,
    modules: &[ModuleDef],
    extra: Router<AppState>,
    closing: CancellationToken,
) -> Router {
    let mut api = Router::new();
    for module in modules {
        api = (module.routes)(api);
    }
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .nest("/api/v1", api)
        .merge(extra)
        .fallback(not_found)
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(closing, timeout_middleware))
        .layer(middleware::from_fn(panic_middleware))
        .layer(middleware::from_fn(envelope_middleware))
        .layer(
            CompressionLayer::new()
                .gzip(true)
                .br(true)
                .compress_when(tower_http::compression::predicate::SizeAbove::new(1024)),
        )
        .layer(middleware::from_fn(tracing_middleware))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            client_ip_middleware,
        ))
        .layer(middleware::from_fn(request_id_middleware))
        .layer(axum::Extension(Arc::new(ReadyLog::default())))
        .with_state(state)
}
