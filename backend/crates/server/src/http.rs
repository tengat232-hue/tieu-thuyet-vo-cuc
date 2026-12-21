//! Router and middleware stack (M0-06 verify stub).

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, MatchedPath, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use http_body_util::BodyExt;
use kernel::RequestId;
use platform::{AppState, ModuleDef};
use serde_json::Value;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, Predicate, SizeAbove};
use tracing::Instrument;
use uuid::Uuid;

use crate::error::envelope_response;
use crate::health;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_LIMIT_BYTES: usize = 65_536;
const GZIP_MIN_BYTES: u16 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

fn valid_request_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

async fn request_id_mw(mut req: Request, next: Next) -> Response {
    let incoming = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| valid_request_id(s))
        .map(str::to_owned);
    let id = incoming.unwrap_or_else(|| Uuid::now_v7().hyphenated().to_string());
    let req_id = RequestId(id.clone());
    req.extensions_mut().insert(req_id);

    let mut resp = next.run(req).await;
    if resp.status() == StatusCode::INTERNAL_SERVER_ERROR {
        let (parts, body) = resp.into_parts();
        let bytes = body
            .collect()
            .await
            .map_or_else(|_| Vec::new(), |c| c.to_bytes().to_vec());
        if let Ok(mut json) = serde_json::from_slice::<Value>(&bytes)
            && json
                .get("error")
                .and_then(|e| e.get("requestId"))
                .and_then(Value::as_str)
                == Some("")
        {
            json["error"]["requestId"] = Value::String(id.clone());
            let updated = serde_json::to_vec(&json).unwrap_or(bytes);
            resp = Response::from_parts(parts, Body::from(updated));
        } else {
            resp = Response::from_parts(parts, Body::from(bytes));
        }
    }
    if resp.status() == StatusCode::PAYLOAD_TOO_LARGE {
        resp = envelope_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "server.body_too_large",
            "request body exceeds 64 KiB limit",
            &id,
            None,
        );
    }
    if let Ok(hv) = HeaderValue::from_str(&id) {
        resp.headers_mut().insert("x-request-id", hv);
    }
    resp
}

async fn trace_mw(req: Request, next: Next) -> Response {
    let method = req.method().as_str().to_owned();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map_or("unmatched", MatchedPath::as_str)
        .to_owned();
    let has_cookie = req.headers().contains_key(header::COOKIE);
    let request_id = req
        .extensions()
        .get::<RequestId>()
        .map_or("", |r| r.0.as_str())
        .to_owned();
    let span = tracing::info_span!(
        "http_request",
        method = %method,
        route = %route,
        request_id = %request_id,
        has_cookie = has_cookie,
        status = tracing::field::Empty,
        latency_ms = tracing::field::Empty,
    );
    let started = Instant::now();
    let resp = next.run(req).instrument(span.clone()).await;
    let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    span.record("status", resp.status().as_u16());
    span.record("latency_ms", latency_ms);
    let _enter = span.enter();
    tracing::info!(
        method = %method,
        route = %route,
        request_id = %request_id,
        has_cookie = has_cookie,
        status = resp.status().as_u16(),
        latency_ms = latency_ms,
        "request completed"
    );
    resp
}

async fn timeout_mw(req: Request, next: Next) -> Response {
    let req_id = req
        .extensions()
        .get::<RequestId>()
        .map_or_else(String::new, |r| r.0.clone());
    match tokio::time::timeout(REQUEST_TIMEOUT, next.run(req)).await {
        Ok(resp) => resp,
        Err(_) => envelope_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "server.timeout",
            "request timed out",
            &req_id,
            None,
        ),
    }
}

async fn real_ip_mw(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let peer_ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip());
    let resolved = match (peer_ip, state.config.trusted_proxy) {
        (Some(peer), Some(trusted)) if peer == trusted => req
            .headers()
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<IpAddr>().ok())
            .unwrap_or(peer),
        (Some(peer), _) => peer,
        (None, _) => IpAddr::from([127, 0, 0, 1]),
    };
    req.extensions_mut().insert(ClientIp(resolved));
    next.run(req).await
}

async fn not_found_handler(req: Request) -> Response {
    let req_id = req
        .extensions()
        .get::<RequestId>()
        .map_or_else(String::new, |r| r.0.clone());
    envelope_response(
        StatusCode::NOT_FOUND,
        "server.not_found",
        "route not found",
        &req_id,
        None,
    )
}

pub fn build_router(state: AppState, modules: &[ModuleDef], extra: Router<AppState>) -> Router {
    let mut api = Router::new();
    for m in modules {
        api = (m.routes)(api);
    }

    let compression = CompressionLayer::new()
        .gzip(true)
        .br(true)
        .compress_when(DefaultPredicate::new().and(SizeAbove::new(GZIP_MIN_BYTES)));

    let panic_layer = CatchPanicLayer::custom(|_| {
        envelope_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal.error",
            "internal server error",
            "",
            None,
        )
    });

    Router::new()
        .route("/health", get(health::health))
        .route("/ready", get(health::ready))
        .nest("/api/v1", api)
        .merge(extra)
        .fallback(not_found_handler)
        .layer(middleware::from_fn_with_state(state.clone(), real_ip_mw))
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
        .layer(middleware::from_fn(timeout_mw))
        .layer(panic_layer)
        .layer(compression)
        .layer(middleware::from_fn(trace_mw))
        .layer(middleware::from_fn(request_id_mw))
        .with_state(state)
}
