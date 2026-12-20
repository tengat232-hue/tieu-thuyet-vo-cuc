//! Structured application errors.
//!
//! Every variant maps to exactly one HTTP status + machine-readable `code`
//! in the API layer (`api::error`). Client-facing messages are generic —
//! internal details stay in the logs.

/// Application-level error. See [`crate::error`] docs.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// 400 — client sent invalid data. Message is safe to show.
    #[error("yêu cầu không hợp lệ: {0}")]
    BadRequest(String),

    /// 401 — missing or invalid credentials.
    #[error("chưa xác thực")]
    Unauthorized,

    /// 403 — authenticated but not allowed.
    #[error("không có quyền thực hiện thao tác này")]
    Forbidden,

    /// 404 — resource not found. The inner string names the resource type only.
    #[error("không tìm thấy: {0}")]
    NotFound(String),

    /// 409 — duplicate / state conflict. Message is safe to show.
    #[error("xung đột: {0}")]
    Conflict(String),

    /// 422 — semantically invalid (e.g. stars out of range).
    #[error("dữ liệu không hợp lệ: {0}")]
    Unprocessable(String),

    /// 429 — rate limited.
    #[error("quá nhiều yêu cầu, vui lòng thử lại sau")]
    TooManyRequests,

    /// 501 — known endpoint, not yet implemented.
    #[error("chưa triển khai: {0}")]
    NotImplemented(String),

    /// 500 — internal failure. The detail is logged, never sent to clients.
    #[error("lỗi hệ thống")]
    Internal(String),
}

impl AppError {
    /// Machine-readable error code for the `{error:{code,...}}` envelope.
    pub fn code(&self) -> &'static str {
        match self {
            AppError::BadRequest(_) => "BAD_REQUEST",
            AppError::Unauthorized => "UNAUTHORIZED",
            AppError::Forbidden => "FORBIDDEN",
            AppError::NotFound(_) => "NOT_FOUND",
            AppError::Conflict(_) => "CONFLICT",
            AppError::Unprocessable(_) => "UNPROCESSABLE",
            AppError::TooManyRequests => "RATE_LIMITED",
            AppError::NotImplemented(_) => "NOT_IMPLEMENTED",
            AppError::Internal(_) => "INTERNAL_ERROR",
        }
    }

    /// Wrap an internal failure. The detail goes to logs only.
    pub fn internal(detail: impl std::fmt::Display) -> Self {
        AppError::Internal(detail.to_string())
    }
}
