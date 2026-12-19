//! Error envelope + request ID.
//!
//! Every error response looks like:
//! `{ "error": { "code": "NOT_FOUND", "message": "...", "request_id": "..." } }`
//! Internal details are logged, never sent to clients.

use axum::{
    extract::FromRequestParts,
    http::{request::Parts, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::convert::Infallible;
use ttvc_domain::AppError;

/// Request ID: honored from the incoming `X-Request-ID` header when present,
/// otherwise generated. Set by [`crate::middleware::request_id`].
#[derive(Debug, Clone)]
pub struct RequestId(pub String);

impl<S> FromRequestParts<S> for RequestId
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<RequestId>()
            .cloned()
            .unwrap_or_else(|| RequestId("unknown".to_string())))
    }
}

/// Handler result alias: errors automatically carry the request ID.
pub type ApiResult<T> = Result<T, ApiError>;

/// Newtype so we can implement `IntoResponse` (orphan rule).
#[derive(Debug)]
pub struct ApiError(pub RequestId, pub AppError);

impl ApiError {
    pub fn new(req_id: RequestId, err: AppError) -> Self {
        Self(req_id, err)
    }
}

fn status_of(err: &AppError) -> StatusCode {
    match err {
        AppError::BadRequest(_) => StatusCode::BAD_REQUEST,
        AppError::Unauthorized => StatusCode::UNAUTHORIZED,
        AppError::Forbidden => StatusCode::FORBIDDEN,
        AppError::NotFound(_) => StatusCode::NOT_FOUND,
        AppError::Conflict(_) => StatusCode::CONFLICT,
        AppError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
        AppError::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
        AppError::NotImplemented(_) => StatusCode::NOT_IMPLEMENTED,
        AppError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// Client-safe message. Internal errors get a generic message; the detail
/// is only written to the logs.
fn client_message(err: &AppError) -> String {
    match err {
        AppError::Internal(_) => "đã xảy ra lỗi, vui lòng thử lại sau".to_string(),
        _ => err.to_string(),
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (req_id, err) = (self.0, self.1);
        let status = status_of(&err);

        // Internal details go to the log, never to the client.
        if let AppError::Internal(detail) = &err {
            tracing::error!(
                event = "api.internal_error",
                request_id = %req_id.0,
                detail = %detail,
                "internal error"
            );
        } else {
            tracing::warn!(
                event = "api.client_error",
                request_id = %req_id.0,
                code = err.code(),
                message = %err,
                "client error"
            );
        }

        let body = json!({
            "error": {
                "code": err.code(),
                "message": client_message(&err),
                "request_id": req_id.0,
            }
        });
        (status, Json(body)).into_response()
    }
}
