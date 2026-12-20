//! Basic fixed-window rate limiter (per IP).
//!
//! `RATE_LIMIT_PER_MINUTE` requests per IP per 60-second window; excess
//! requests get 429. In-memory — for multi-instance deployments, move this
//! state to Redis (see `CacheAdapter`).

use axum::{
    extract::{ConnectInfo, Request},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::error::RequestId;

pub struct RateLimiter {
    limit: u32,
    window: Duration,
    hits: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl RateLimiter {
    pub fn new(limit_per_minute: u32) -> Self {
        Self {
            limit: limit_per_minute.max(1),
            window: Duration::from_secs(60),
            hits: Mutex::new(HashMap::new()),
        }
    }

    /// Returns true when the request is allowed.
    fn allow(&self, ip: IpAddr) -> bool {
        let mut hits = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        // Opportunistic cleanup to bound memory.
        if hits.len() > 50_000 {
            let window = self.window;
            hits.retain(|_, (_, start)| start.elapsed() < window * 2);
        }
        let now = Instant::now();
        match hits.get_mut(&ip) {
            Some((count, start)) => {
                if now.duration_since(*start) >= self.window {
                    *count = 1;
                    *start = now;
                    true
                } else if *count < self.limit {
                    *count += 1;
                    true
                } else {
                    false
                }
            }
            None => {
                hits.insert(ip, (1, now));
                true
            }
        }
    }
}

fn client_ip(req: &Request) -> IpAddr {
    // Prefer the direct peer address (set via ConnectInfo in main).
    if let Some(ConnectInfo(addr)) = req.extensions().get::<ConnectInfo<SocketAddr>>() {
        return addr.ip();
    }
    // Fall back to X-Forwarded-For when behind a proxy.
    if let Some(forwarded) = req
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
    {
        if let Some(first) = forwarded.split(',').next() {
            if let Ok(ip) = first.trim().parse::<IpAddr>() {
                return ip;
            }
        }
    }
    // Unknown — bucket together (conservative).
    IpAddr::from([0, 0, 0, 0])
}

pub async fn rate_limit(
    axum::extract::State(limiter): axum::extract::State<Arc<RateLimiter>>,
    req: Request,
    next: Next,
) -> Response {
    if limiter.allow(client_ip(&req)) {
        return next.run(req).await;
    }
    let req_id = req
        .extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId("unknown".to_string()));
    let body = json!({
        "error": {
            "code": "RATE_LIMITED",
            "message": "quá nhiều yêu cầu, vui lòng thử lại sau",
            "request_id": req_id.0,
        }
    });
    (StatusCode::TOO_MANY_REQUESTS, Json(body)).into_response()
}
