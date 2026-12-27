//! `admin_config` part: settings and flags routes, declared only (ID-03).

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{FlagDto, PutFlagRequest, PutSettingRequest, SettingDto};

#[utoipa::path(
    get,
    path = "/api/v1/admin/settings",
    responses((status = 200, description = "Every setting", body = Vec<SettingDto>))
)]
pub async fn list_settings(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.admin_config"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/settings/{key}",
    params(("key" = String, Path, description = "Setting key")),
    request_body = PutSettingRequest,
    responses((status = 204, description = "Setting changed"))
)]
pub async fn put_setting(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.admin_config"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/flags",
    responses((status = 200, description = "Every flag", body = Vec<FlagDto>))
)]
pub async fn list_flags(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.admin_config"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/flags/{key}",
    params(("key" = String, Path, description = "Flag key")),
    request_body = PutFlagRequest,
    responses((status = 204, description = "Flag changed"))
)]
pub async fn put_flag(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.admin_config"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_settings, put_setting, list_flags, put_flag),
    components(schemas(SettingDto, PutSettingRequest, FlagDto, PutFlagRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/settings", get(list_settings))
        .route("/admin/settings/{key}", put(put_setting))
        .route("/admin/flags", get(list_flags))
        .route("/admin/flags/{key}", put(put_flag))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "governance",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}
