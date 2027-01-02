//! `inbox` part: the inbox, declared only (CN-03); NT-01 builds it.

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::dto::{
    NoticeDto, NoticeKindDto, NoticePageDto, ReadNotificationsRequest, UnreadCountDto,
};

#[utoipa::path(
    get,
    path = "/api/v1/me/notifications",
    params(("cursor" = Option<String>, Query, description = "cursor"), ("limit" = Option<u32>, Query, description = "limit")),
    responses((status = 200, description = "The notices", body = NoticePageDto))
)]
pub async fn notifications(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("notify.inbox"), &request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/me/notifications/unread-count",
    responses((status = 200, description = "At most 99", body = UnreadCountDto))
)]
pub async fn unread_count(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("notify.inbox"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/notifications/read",
    request_body = ReadNotificationsRequest,
    responses((status = 204, description = "Marked read"))
)]
pub async fn read_notifications(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("notify.inbox"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(notifications, unread_count, read_notifications),
    components(schemas(
        NoticePageDto,
        NoticeDto,
        NoticeKindDto,
        UnreadCountDto,
        ReadNotificationsRequest
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/notifications", get(notifications))
        .route("/me/notifications/unread-count", get(unread_count))
        .route("/me/notifications/read", post(read_notifications))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "notify",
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
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until NT-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.declared("GET", "/api/v1/me/notifications").await;
        t.declared("GET", "/api/v1/me/notifications/unread-count")
            .await;
        t.declared("POST", "/api/v1/me/notifications/read").await;
    }
}
