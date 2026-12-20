//! Upload routes — stubbed for now.
//!
//! Real implementation (magic-byte validation, virus scan, image
//! normalization) follows doc 06. Until then, these endpoints fail loudly
//! with 501 instead of pretending to work.

use axum::http::StatusCode;

use crate::error::{ApiError, ApiResult, RequestId};

#[utoipa::path(
    post,
    path = "/api/v1/uploads",
    tag = "uploads",
    responses((status = 501, description = "Not implemented yet"))
)]
pub async fn upload(req_id: RequestId) -> ApiResult<StatusCode> {
    Err(ApiError(
        req_id,
        ttvc_domain::AppError::NotImplemented(
            "upload file chưa được triển khai — xem doc 06 (pipeline upload)".into(),
        ),
    ))
}
