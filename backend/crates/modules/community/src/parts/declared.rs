//! Reference for the proof of the CN-03 pack: declared routes. Never merged.
#![allow(dead_code, clippy::pedantic)]

use std::collections::BTreeMap;

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{get, patch, post, put};
use kernel::RequestId;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommunitySort {
    Top,
    New,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommunityState {
    Visible,
    Hidden,
    Deleted,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityPerson {
    pub id: String,
    pub handle: String,
    pub display_name: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityComment {
    pub id: String,
    pub state: CommunityState,
    #[schema(required = true)]
    pub author: Option<CommunityPerson>,
    pub is_author_reply: bool,
    #[schema(required = true)]
    pub body: Option<String>,
    pub created_at: String,
    pub edited: bool,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    #[schema(required = true)]
    pub chapter_number: Option<i32>,
    pub reply_count: i32,
    #[schema(no_recursion)]
    pub replies: Vec<CommunityComment>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityComments {
    pub items: Vec<CommunityComment>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityGetChaptersIdCommentCountsAnswer {
    pub total: i32,
    pub paragraphs: BTreeMap<String, u32>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityPostCommentsRequest {
    pub story_id: String,
    pub chapter_id: Option<String>,
    pub paragraph_id: Option<String>,
    pub parent_id: Option<String>,
    pub body: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityPatchCommentsIdRequest {
    pub body: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommunityReasonCode {
    Spam,
    Harassment,
    Hate,
    Violence,
    Sexual,
    Minors,
    Copyright,
    NotReady,
    WrongInfo,
    Other,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityPostCommentsIdHideRequest {
    pub reason: Option<CommunityReasonCode>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityPostCommentsIdRestoreRequest {
    pub reason: Option<CommunityReasonCode>,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityGetStudioCommentsAnswerItemsItemStory {
    pub id: String,
    pub slug: String,
    pub title: String,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityGetStudioCommentsAnswerItemsItem {
    pub id: String,
    pub state: CommunityState,
    #[schema(required = true)]
    pub author: Option<CommunityPerson>,
    pub is_author_reply: bool,
    #[schema(required = true)]
    pub body: Option<String>,
    pub created_at: String,
    pub edited: bool,
    #[schema(required = true)]
    pub paragraph_id: Option<String>,
    #[schema(required = true)]
    pub chapter_number: Option<i32>,
    pub reply_count: i32,
    #[schema(no_recursion)]
    pub replies: Vec<CommunityComment>,
    pub story: CommunityGetStudioCommentsAnswerItemsItemStory,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityGetStudioCommentsAnswer {
    pub items: Vec<CommunityGetStudioCommentsAnswerItemsItem>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommunityPutStoriesIdRatingRequest {
    pub score: i32,
}

#[derive(ToSchema)]
#[schema(rename_all = "camelCase")]
pub struct CommunityGetAuthorsIdFollowAnswer {
    pub following: bool,
}

#[utoipa::path(
    get,
    path = "/api/v1/stories/{slug}/comments",
    params(
        ("sort" = Option<CommunitySort>, Query),
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = CommunityComments))
)]
pub async fn get_stories_slug_comments(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}/comments",
    params(
        ("paragraphId" = Option<String>, Query),
        ("sort" = Option<CommunitySort>, Query),
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = CommunityComments))
)]
pub async fn get_chapters_id_comments(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/comments/{id}/replies",
    params(
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = CommunityComments))
)]
pub async fn get_comments_id_replies(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/chapters/{id}/comment-counts",
    responses((status = 200, body = CommunityGetChaptersIdCommentCountsAnswer))
)]
pub async fn get_chapters_id_comment_counts(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/comments",
    request_body = CommunityPostCommentsRequest,
    responses((status = 201, body = CommunityComment))
)]
pub async fn post_comments(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    patch,
    path = "/api/v1/comments/{id}",
    request_body = CommunityPatchCommentsIdRequest,
    responses((status = 200, body = CommunityComment))
)]
pub async fn patch_comments_id(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/comments/{id}",
    responses((status = 204))
)]
pub async fn delete_comments_id(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/comments/{id}/hide",
    request_body = CommunityPostCommentsIdHideRequest,
    responses((status = 204))
)]
pub async fn post_comments_id_hide(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    post,
    path = "/api/v1/comments/{id}/restore",
    request_body = CommunityPostCommentsIdRestoreRequest,
    responses((status = 204))
)]
pub async fn post_comments_id_restore(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/studio/comments",
    params(
        ("storyId" = Option<String>, Query),
        ("unanswered" = Option<String>, Query),
        ("cursor" = Option<String>, Query),
    ),
    responses((status = 200, body = CommunityGetStudioCommentsAnswer))
)]
pub async fn get_studio_comments(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    put,
    path = "/api/v1/stories/{id}/rating",
    request_body = CommunityPutStoriesIdRatingRequest,
    responses((status = 204))
)]
pub async fn put_stories_id_rating(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/rating",
    responses((status = 204))
)]
pub async fn delete_stories_id_rating(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    put,
    path = "/api/v1/stories/{id}/follow",
    responses((status = 204))
)]
pub async fn put_stories_id_follow(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/stories/{id}/follow",
    responses((status = 204))
)]
pub async fn delete_stories_id_follow(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    put,
    path = "/api/v1/authors/{id}/follow",
    responses((status = 204))
)]
pub async fn put_authors_id_follow(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    delete,
    path = "/api/v1/authors/{id}/follow",
    responses((status = 204))
)]
pub async fn delete_authors_id_follow(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[utoipa::path(
    get,
    path = "/api/v1/authors/{id}/follow",
    responses((status = 200, body = CommunityGetAuthorsIdFollowAnswer))
)]
pub async fn get_authors_id_follow(Extension(id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("community"), &id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        get_stories_slug_comments,
        get_chapters_id_comments,
        get_comments_id_replies,
        get_chapters_id_comment_counts,
        post_comments,
        patch_comments_id,
        delete_comments_id,
        post_comments_id_hide,
        post_comments_id_restore,
        get_studio_comments,
        put_stories_id_rating,
        delete_stories_id_rating,
        put_stories_id_follow,
        delete_stories_id_follow,
        put_authors_id_follow,
        delete_authors_id_follow,
        get_authors_id_follow
    ),
    components(schemas(CommunitySort))
)]
struct Api;

fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{slug}/comments", get(get_stories_slug_comments))
        .route("/chapters/{id}/comments", get(get_chapters_id_comments))
        .route("/comments/{id}/replies", get(get_comments_id_replies))
        .route(
            "/chapters/{id}/comment-counts",
            get(get_chapters_id_comment_counts),
        )
        .route("/comments", post(post_comments))
        .route(
            "/comments/{id}",
            patch(patch_comments_id).delete(delete_comments_id),
        )
        .route("/comments/{id}/hide", post(post_comments_id_hide))
        .route("/comments/{id}/restore", post(post_comments_id_restore))
        .route("/studio/comments", get(get_studio_comments))
        .route(
            "/stories/{id}/rating",
            put(put_stories_id_rating).delete(delete_stories_id_rating),
        )
        .route(
            "/stories/{id}/follow",
            put(put_stories_id_follow).delete(delete_stories_id_follow),
        )
        .route(
            "/authors/{id}/follow",
            put(put_authors_id_follow)
                .delete(delete_authors_id_follow)
                .get(get_authors_id_follow),
        )
}

pub(crate) const fn declared() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}
