//! Router assembly and middleware stack (BACKEND section 3).

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::FutureExt as _;
use kernel::RequestId;
use platform::{AppState, ModuleDef};
use tower_http::compression::CompressionLayer;
use tower_http::limit::RequestBodyLimitLayer;

use crate::error::envelope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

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

async fn ready(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
) -> Response {
    if ready_ok(&state).await {
        Json(serde_json::json!({ "status": "ok" })).into_response()
    } else {
        envelope(503, "server.not_ready", &request_id)
    }
}

async fn ready_ok(state: &AppState) -> bool {
    if state.db.ping().await.is_err() {
        return false;
    }
    // No pending migrations: every known version is applied.
    let applied: Result<Vec<i64>, _> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(state.db.pool())
            .await;
    match applied {
        Ok(versions) => crate::KNOWN_MIGRATIONS.iter().all(|v| versions.contains(v)),
        Err(_) => false,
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
        .map_or_else(
            || request.uri().path().to_owned(),
            |p| p.as_str().to_owned(),
        );
    let has_cookie = request.headers().contains_key(header::COOKIE);
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map_or_else(String::new, |r| r.0.clone());
    let response = next.run(request).await;
    tracing::info!(
        request_id = %request_id,
        method = %method,
        route = %route,
        status = response.status().as_u16(),
        latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        has_cookie,
        "request"
    );
    response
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

async fn timeout_middleware(request: Request, next: Next) -> Response {
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId(uuid::Uuid::now_v7().to_string()));
    match tokio::time::timeout(Duration::from_secs(10), next.run(request)).await {
        Ok(response) => response,
        Err(_) => envelope(503, "server.timeout", &request_id),
    }
}

async fn body_limit_middleware(request: Request, next: Next) -> Response {
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId(uuid::Uuid::now_v7().to_string()));
    let response = next.run(request).await;
    if response.status() == StatusCode::PAYLOAD_TOO_LARGE {
        envelope(413, "server.body_too_large", &request_id)
    } else {
        response
    }
}

async fn panic_middleware(request: Request, next: Next) -> Response {
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId(uuid::Uuid::now_v7().to_string()));
    match std::panic::AssertUnwindSafe(next.run(request))
        .catch_unwind()
        .await
    {
        Ok(response) => response,
        Err(_) => envelope(500, "internal.error", &request_id),
    }
}

async fn not_found(request: Request) -> Response {
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId(uuid::Uuid::now_v7().to_string()));
    envelope(404, "server.not_found", &request_id)
}

pub fn build_router(state: AppState, modules: &[ModuleDef], extra: Router<AppState>) -> Router {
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
        .layer(middleware::from_fn(body_limit_middleware))
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT))
        .layer(middleware::from_fn(timeout_middleware))
        .layer(middleware::from_fn(panic_middleware))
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
        .with_state(state)
}
