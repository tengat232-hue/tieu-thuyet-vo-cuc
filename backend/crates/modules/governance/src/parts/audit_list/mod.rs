//! `audit_list` part: the audit route, declared only (ID-03 builds it).

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::get;
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{AuditActorDto, AuditItemDto, AuditPageDto};

#[utoipa::path(
    get,
    path = "/api/v1/admin/audit",
    params(
        ("actor" = Option<String>, Query, description = "Actor id"),
        ("action" = Option<String>, Query, description = "Action"),
        ("target" = Option<String>, Query, description = "Target"),
        ("from" = Option<String>, Query, description = "From time"),
        ("to" = Option<String>, Query, description = "To time"),
        ("cursor" = Option<String>, Query, description = "Cursor")
    ),
    responses((status = 200, description = "Audit rows", body = AuditPageDto))
)]
pub async fn list_audit(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("governance.audit_list"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_audit),
    components(schemas(AuditPageDto, AuditItemDto, AuditActorDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/admin/audit", get(list_audit))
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
            list_audit(Extension(RequestId("cn01-test".to_owned())))
                .await
                .status(),
            StatusCode::NOT_IMPLEMENTED,
            "GET /api/v1/admin/audit"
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
            .entry("/api/v1/admin/audit".to_owned())
            .or_default()
            .insert("get".to_owned());
        assert_eq!(declared, expected);
    }
}
