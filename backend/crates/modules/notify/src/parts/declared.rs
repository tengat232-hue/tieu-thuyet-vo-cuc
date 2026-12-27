//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, post};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotifyKind {
    NewChapters,
    Decision,
    System,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct NotifyNotice {
    pub id: String,
    pub kind: NotifyKind,
    pub at: String,
    pub read: bool,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub path: Option<String>,
    #[schema(required = true)]
    pub first: Option<i32>,
    #[schema(required = true)]
    pub last: Option<i32>,
    #[schema(required = true)]
    pub action: Option<String>,
    #[schema(required = true)]
    pub text: Option<String>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct NotifyGetMeNotificationsAnswer {
    pub items: Vec<NotifyNotice>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct NotifyGetMeNotificationsUnreadCountAnswer {
    pub count: i32,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotifyPostMeNotificationsReadRequest {
    pub ids: Option<Vec<String>>,
    pub up_to: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/v1/me/notifications",
    params(
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = NotifyGetMeNotificationsAnswer))
)]
pub async fn get_me_notifications(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("notify"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/me/notifications/unread-count",
    responses((status = 200, body = NotifyGetMeNotificationsUnreadCountAnswer))
)]
pub async fn get_me_notifications_unread_count(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("notify"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/me/notifications/read",
    request_body = NotifyPostMeNotificationsReadRequest,
    responses((status = 204))
)]
pub async fn post_me_notifications_read(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("notify"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    get_me_notifications,
    get_me_notifications_unread_count,
    post_me_notifications_read,
))]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/notifications", get(get_me_notifications))
        .route(
            "/me/notifications/unread-count",
            get(get_me_notifications_unread_count),
        )
        .route("/me/notifications/read", post(post_me_notifications_read))
}

pub(crate) const fn declared() -> ModuleDef {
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
