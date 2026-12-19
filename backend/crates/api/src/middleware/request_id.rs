//! Request-ID middleware.
//!
//! Honors an incoming `X-Request-ID` header, otherwise generates a UUID.
//! The ID is stored in request extensions (for handlers/logging) and echoed
//! back in the `X-Request-ID` response header.

use axum::{extract::Request, middleware::Next, response::Response};
use uuid::Uuid;

use crate::error::RequestId;

pub async fn request_id(mut req: Request, next: Next) -> Response {
    let id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    req.extensions_mut().insert(RequestId(id.clone()));
    // Make it visible to tracing spans for this request.
    let span = tracing::info_span!("request", request_id = %id);
    let _guard = span.enter();

    let mut res = next.run(req).await;
    if let Ok(value) = id.parse() {
        res.headers_mut().insert("x-request-id", value);
    }
    res
}
