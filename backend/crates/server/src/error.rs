//! Standard error envelope (API.md section 1).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId};

pub fn error_response(err: &AppError, request_id: &RequestId) -> Response {
    let mut error = serde_json::json!({
        "code": err.code,
        "message": err.code,
        "requestId": request_id.0,
    });
    if let Some(fields) = &err.fields {
        error["fields"] = serde_json::json!(fields);
    }
    let status = StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}

pub fn envelope(status: u16, code: &'static str, request_id: &RequestId) -> Response {
    let err = AppError {
        code,
        status,
        fields: None,
        source: None,
    };
    error_response(&err, request_id)
}
