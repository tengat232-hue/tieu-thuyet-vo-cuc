//! Reference for the proof of the CN-02 pack. Never merged.
#![allow(dead_code, clippy::pedantic)]

use axum::Router;
use axum::extract::Extension;
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use catalog::api::ListedStoryDto;
use kernel::RequestId;
use platform::AppState;
use platform::http::error_response;
use utoipa::ToSchema;
use uuid::Uuid;

macro_rules! dto {
    ($($name:ident { $($(#[$attr:meta])* $field:ident: $kind:ty,)* })*) => {
        $(#[derive(ToSchema)]
        #[schema(rename_all = "camelCase")]
        pub struct $name { $($(#[$attr])* pub $field: $kind,)* })*
    };
}

dto! {
    ShelfItemDto { story_id: Uuid, title: String, #[schema(required = true)] story: Option<ListedStoryDto>,
        in_reading: bool, is_favorite: bool, #[schema(required = true)] last_read_at: Option<String>,
        #[schema(required = true)] chapter_number: Option<u32>,
        #[schema(required = true)] paragraph_id: Option<String>, read_count: u32, new_chapters: u32, }
    ShelfPage { items: Vec<ShelfItemDto>, #[schema(required = true)] next_cursor: Option<String>, }
    ShelfDto { items: Vec<ShelfItemDto>, }
    ShelfRequest { in_reading: Option<bool>, is_favorite: Option<bool>, }
    ProgressRequest { chapter_number: u32, paragraph_id: Option<String>, at: String, }
    MergeItemRequest { story_id: Uuid, chapter_number: u32, paragraph_id: Option<String>, at: String, }
    MergeRequest { items: Vec<MergeItemRequest>, }
    MergedDto { skipped: Vec<Uuid>, }
    BookmarkStoryDto { id: Uuid, #[schema(required = true)] slug: Option<String>, title: String, }
    BookmarkDto { id: Uuid, story: BookmarkStoryDto, chapter_number: u32, chapter_title: String,
        #[schema(required = true)] paragraph_id: Option<String>,
        #[schema(required = true)] note: Option<String>, created_at: String, }
    BookmarkPage { items: Vec<BookmarkDto>, #[schema(required = true)] next_cursor: Option<String>, }
    BookmarkRequest { chapter_id: Uuid, paragraph_id: Option<String>, note: Option<String>, }
    BookmarkIdDto { id: Uuid, }
}

macro_rules! declare {
    ($name:ident, $method:ident, $path:tt, ($($params:tt)*), ($($request:tt)*), ($($answers:tt)*)) => {
        #[utoipa::path($method, path = $path, params($($params)*), $($request)* responses($($answers)*))]
        pub async fn $name(Extension(request_id): Extension<RequestId>) -> Response {
            error_response(&platform::not_built("library"), &request_id)
        }
    };
}

declare!(shelf, get, "/api/v1/me/library", (("shelf" = Option<String>, Query), ("q" = Option<String>, Query), ("sort" = Option<String>, Query), ("cursor" = Option<String>, Query)), (), ((status = 200, body = ShelfPage)));
declare!(
    recent,
    get,
    "/api/v1/me/library/recent",
    (),
    (),
    ((status = 200, body = ShelfDto))
);
declare!(
    put_shelf,
    put,
    "/api/v1/me/library/{storyId}",
    (),
    (request_body = ShelfRequest,),
    (status = 204)
);
declare!(
    delete_shelf,
    delete,
    "/api/v1/me/library/{storyId}",
    (),
    (),
    (status = 204)
);
declare!(
    progress,
    put,
    "/api/v1/me/progress/{storyId}",
    (),
    (request_body = ProgressRequest,),
    (status = 204)
);
declare!(
    merge,
    post,
    "/api/v1/me/progress/merge",
    (),
    (request_body = MergeRequest,),
    ((status = 200, body = MergedDto))
);
declare!(bookmarks, get, "/api/v1/me/bookmarks", (("cursor" = Option<String>, Query)), (), ((status = 200, body = BookmarkPage)));
declare!(
    new_bookmark,
    post,
    "/api/v1/me/bookmarks",
    (),
    (request_body = BookmarkRequest,),
    ((status = 200, body = BookmarkIdDto))
);
declare!(
    delete_bookmark,
    delete,
    "/api/v1/me/bookmarks/{id}",
    (),
    (),
    (status = 204)
);

#[derive(utoipa::OpenApi)]
#[openapi(paths(
    shelf,
    recent,
    put_shelf,
    delete_shelf,
    progress,
    merge,
    bookmarks,
    new_bookmark,
    delete_bookmark
))]
struct Api;

pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/library", get(shelf))
        .route("/me/library/recent", get(recent))
        .route("/me/library/{storyId}", put(put_shelf).delete(delete_shelf))
        .route("/me/progress/{storyId}", put(progress))
        .route("/me/progress/merge", post(merge))
        .route("/me/bookmarks", get(bookmarks).post(new_bookmark))
        .route("/me/bookmarks/{id}", delete(delete_bookmark))
}
