//! Admin / moderator routes.

use axum::{
    extract::{Path, Query, State},
    Json,
};
use std::sync::Arc;
use ttvc_app::admin;
use ttvc_domain::{AppError, ReportId, ReportStatus, Role, UserId};

use crate::{
    dto::{BanRequest, PageQuery, ReportListQuery, ReportResponse, ResolveReportRequest, SetRoleRequest, UserResponse},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::Auth,
    state::AppState,
};

#[utoipa::path(
    get,
    path = "/api/v1/admin/reports",
    tag = "admin",
    params(ReportListQuery),
    responses((status = 200, description = "Violation reports", body = Vec<ReportResponse>))
)]
pub async fn list_reports(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Query(q): Query<ReportListQuery>,
) -> ApiResult<Json<Vec<ReportResponse>>> {
    let status = q
        .status
        .map(|s| {
            ReportStatus::parse(&s)
                .map_err(|e| ApiError(req_id.clone(), e))
        })
        .transpose()?;
    let reports = admin::list_reports(
        &state.db,
        &actor,
        status,
        q.limit.unwrap_or(20),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(reports.into_iter().map(ReportResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/reports/{id}/resolve",
    tag = "admin",
    request_body = ResolveReportRequest,
    responses(
        (status = 200, description = "Report resolved", body = ReportResponse),
        (status = 403, description = "ban_user requires admin")
    )
)]
pub async fn resolve_report(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<ResolveReportRequest>,
) -> ApiResult<Json<ReportResponse>> {
    let report_id: ReportId = id.parse().map_err(|_| {
        ApiError(req_id.clone(), AppError::BadRequest("id báo cáo không hợp lệ".into()))
    })?;
    let action = admin::ResolveAction::parse(&body.action).map_err(|e| ApiError(req_id.clone(), e))?;
    let report = admin::resolve_report(&state.db, &actor, report_id, action)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(ReportResponse::from(report)))
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    tag = "admin",
    params(PageQuery),
    responses((status = 200, description = "User list", body = Vec<UserResponse>))
)]
pub async fn list_users(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Vec<UserResponse>>> {
    let users = admin::list_users(
        &state.db,
        &actor,
        q.limit.unwrap_or(20),
        q.offset.unwrap_or(0),
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(users.into_iter().map(UserResponse::from).collect()))
}

#[utoipa::path(
    patch,
    path = "/api/v1/admin/users/{id}/role",
    tag = "admin",
    request_body = SetRoleRequest,
    responses(
        (status = 200, description = "Role updated", body = UserResponse),
        (status = 400, description = "Guard violation (self-demotion / last admin)")
    )
)]
pub async fn set_role(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<SetRoleRequest>,
) -> ApiResult<Json<UserResponse>> {
    let user_id: UserId = id.parse().map_err(|_| {
        ApiError(req_id.clone(), AppError::BadRequest("id người dùng không hợp lệ".into()))
    })?;
    let role = Role::parse(&body.role).map_err(|e| ApiError(req_id.clone(), e))?;
    let user = admin::set_user_role(&state.db, &actor, user_id, role)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(UserResponse::from(user)))
}

#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{id}/ban",
    tag = "admin",
    request_body = BanRequest,
    responses(
        (status = 200, description = "User banned", body = UserResponse),
        (status = 400, description = "Guard violation (self-ban / last admin)")
    )
)]
pub async fn ban_user(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
    Path(id): Path<String>,
    Json(body): Json<BanRequest>,
) -> ApiResult<Json<UserResponse>> {
    let user_id: UserId = id.parse().map_err(|_| {
        ApiError(req_id.clone(), AppError::BadRequest("id người dùng không hợp lệ".into()))
    })?;
    let user = admin::ban_user(&state.db, &actor, user_id, body.days)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    Ok(Json(UserResponse::from(user)))
}
