//! `admin_users` part: routes declared only (CN-01); ID-01/02/03 build them.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{AdminUserDto, AdminUserItemDto, AdminUserPageDto, PutRolesRequest};

#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    params(("q" = Option<String>, Query, description = "Search"), ("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "Declared, not built", body = AdminUserPageDto))
)]
pub async fn list_users(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.admin_users"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}",
    params(("id" = String, Path, description = "User id")),
    responses((status = 200, description = "Declared, not built", body = AdminUserDto))
)]
pub async fn get_user(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.admin_users"), &request_id)
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{id}/roles",
    params(("id" = String, Path, description = "User id")),
    request_body = PutRolesRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn put_roles(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.admin_users"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_users, get_user, put_roles),
    components(schemas(AdminUserDto, AdminUserItemDto, AdminUserPageDto, PutRolesRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/users", get(list_users))
        .route("/admin/users/{id}", get(get_user))
        .route("/admin/users/{id}/roles", put(put_roles))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::collections::{BTreeMap, BTreeSet};

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test]
    async fn declared_routes_answer_not_built() {
        assert_eq!(
            list_users(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/admin/users"
        );
        assert_eq!(
            get_user(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/admin/users/{{id}}"
        );
        assert_eq!(
            put_roles(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "PUT /api/v1/admin/users/{{id}}/roles"
        );
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/admin/users".to_owned())
            .or_default()
            .insert("get".to_owned());
        expected
            .entry("/api/v1/admin/users/{id}".to_owned())
            .or_default()
            .insert("get".to_owned());
        expected
            .entry("/api/v1/admin/users/{id}/roles".to_owned())
            .or_default()
            .insert("put".to_owned());
        assert_eq!(declared, expected);
    }
}
