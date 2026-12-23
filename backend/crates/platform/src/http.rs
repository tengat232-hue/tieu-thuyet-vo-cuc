//! Request-level types shared by `server` and the modules (M0-31 contract, issue #96).

use std::net::IpAddr;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId};

/// The real client IP, a request extension set by the `server` middleware (M0-06).
///
/// It trusts `X-Real-IP` only from `VOCUC_TRUSTED_PROXY`. It lives in `platform`
/// so module crates, which may not depend on `server`, can read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

/// The standard error envelope (API.md section 1). Nothing else may build one.
///
/// A server fault with a source is logged here, once, with its chain of causes. The
/// chain is in the `Display` form: `Debug` prints refused rows (SECURITY section 7).
/// The response never contains the cause.
pub fn error_response(err: &AppError, request_id: &RequestId) -> Response {
    let status = StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if let Some(source) = &err.source
        && status.is_server_error()
    {
        tracing::error!(
            request_id = %request_id.0,
            code = err.code,
            cause = %format_args!("{source:#}"),
            "request failed"
        );
    }
    let mut error = serde_json::json!({
        "code": err.code,
        "message": err.code,
        "requestId": request_id.0,
    });
    if let Some(fields) = &err.fields {
        error["fields"] = serde_json::json!(fields);
    }
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}
