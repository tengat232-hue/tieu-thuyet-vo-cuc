//! Standard error envelope (API.md section 1).

use axum::response::Response;
use kernel::{AppError, RequestId};

pub use platform::http::error_response;

pub fn envelope(status: u16, code: &'static str, request_id: &RequestId) -> Response {
    let err = AppError {
        code,
        status,
        fields: None,
        source: None,
        details: None,
    };
    error_response(&err, request_id)
}
