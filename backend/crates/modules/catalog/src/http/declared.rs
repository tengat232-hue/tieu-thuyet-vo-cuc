//! Reference for the proof of the CN-02 pack. Never merged.
#![allow(dead_code, clippy::pedantic)]

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Extension, Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post, put};
use kernel::RequestId;
use platform::AppState;
use platform::http::error_response;
use utoipa::ToSchema;
use uuid::Uuid;

use super::chapters::BlockDocumentSchema;
use super::stories::{CoverDto, ListedStoryDto, NameDto};
use crate::parts::{answer, genres as tree, story_page};

macro_rules! dto {
    ($($name:ident { $($(#[$attr:meta])* $field:ident: $kind:ty,)* })*) => {
        $(#[derive(ToSchema)]
        #[schema(rename_all = "camelCase")]
        pub struct $name { $($(#[$attr])* pub $field: $kind,)* })*
    };
}

dto! {
    ChapterRowDto { id: Uuid, number: u32, title: String, published_at: String, word_count: u32, }
    ChapterRowPage { items: Vec<ChapterRowDto>, #[schema(required = true)] next_cursor: Option<String>, }
    MilestoneDto { number: u32, title: String, }
    ThreadDto { chapter_count: u32, milestones: Vec<MilestoneDto>, }
    GenreChildDto { id: i32, slug: String, name: String, story_count: u32, }
    GenreDto { id: i32, slug: String, name: String, story_count: u32, children: Vec<GenreChildDto>, }
    GenresDto { items: Vec<GenreDto>, }
    TagDto { slug: String, name: String, story_count: u32, }
    TagsDto { items: Vec<TagDto>, }
    CardPage { items: Vec<ListedStoryDto>, #[schema(required = true)] next_cursor: Option<String>, }
    AuthorPageDto { user_id: Uuid, handle: String, pen_name: String, bio: String, total_reads: u64,
        follower_count: u32, stories: CardPage, }
    AuthorProfileRequest { pen_name: String, bio: Option<String>, }
    AuthorProfileDto { handle: String, pen_name: String, bio: String, }
    StudioMilestoneDto { chapter_id: Uuid, number: u32, title: String, }
    StudioStoryDto { id: Uuid, slug: String, title: String, synopsis: String,
        #[schema(required = true)] cover: Option<CoverDto>, progress: String, review_state: String,
        #[schema(required = true)] review_reason: Option<String>, genre_ids: Vec<i32>,
        tags: Vec<String>, milestones: Vec<StudioMilestoneDto>, published_chapter_count: u32,
        draft_count: u32, word_count: u64, follower_count: u32, author_follower_count: u32,
        updated_at: String, version: u32, }
    StudioStoryPage { items: Vec<StudioStoryDto>, #[schema(required = true)] next_cursor: Option<String>, }
    NewStoryRequest { title: String, }
    PatchStoryRequest { title: Option<String>, synopsis: Option<String>, progress: Option<String>,
        cover_media_id: Option<Uuid>, genre_ids: Option<Vec<i32>>, tags: Option<Vec<String>>, }
    SubmitDto { review_state: String, }
    MilestoneRequest { chapter_id: Uuid, title: String, }
    StudioChapterRowDto { id: Uuid, story_id: Uuid, #[schema(required = true)] number: Option<u32>,
        title: String, state: String, word_count: u32, has_draft: bool, version: u32, }
    StudioChapterPage { items: Vec<StudioChapterRowDto>,
        #[schema(required = true)] next_cursor: Option<String>, }
    StudioChapterDto { id: Uuid, story_id: Uuid, #[schema(required = true)] number: Option<u32>,
        title: String, state: String, content: BlockDocumentSchema, word_count: u32,
        has_draft: bool, version: u32, }
    NewChapterRequest { title: Option<String>, }
    OrderRequest { chapter_id: Uuid, after: Option<Uuid>, }
    PatchChapterRequest { title: Option<String>, content: Option<BlockDocumentSchema>, }
    NewIdDto { block: u32, id: String, }
    SavedDto { version: u32, word_count: u32, new_ids: Vec<NewIdDto>, }
    PublishedDto { number: u32, visible: bool, #[schema(required = true)] path: Option<String>, }
    ImportRequest { import_id: Uuid, encoding: String, chapters: Vec<u32>, }
    ImportIdDto { import_id: Uuid, }
    CreatedDto { created: u32, }
    PreviewChapterDto { title: String, word_count: u32, start: String, }
    PreviewDto { encoding: String, chapters: Vec<PreviewChapterDto>, }
    ImportDto { state: String, #[schema(required = true)] failure: Option<String>, sure: bool,
        skipped_images: u32, previews: Vec<PreviewDto>, }
}

macro_rules! declare {
    ($name:ident, $method:ident, $path:tt, ($($params:tt)*), ($($request:tt)*), ($($answers:tt)*)) => {
        #[utoipa::path($method, path = $path, params($($params)*), $($request)* responses($($answers)*))]
        pub async fn $name(Extension(request_id): Extension<RequestId>) -> Response {
            error_response(&platform::not_built("catalog"), &request_id)
        }
    };
}

declare! { chapters, get, "/api/v1/stories/{slug}/chapters", (("cursor" = Option<String>, Query)), (), ((status = 200, body = ChapterRowPage)) }
declare! { thread, get, "/api/v1/stories/{slug}/thread", (), (), ((status = 200, body = ThreadDto)) }
declare! { genres, get, "/api/v1/genres", (), (), ((status = 200, body = GenresDto)) }
declare! { tags, get, "/api/v1/tags/popular", (), (), ((status = 200, body = TagsDto)) }
declare! { author, get, "/api/v1/authors/{handle}", (("cursor" = Option<String>, Query)), (), ((status = 200, body = AuthorPageDto)) }
declare! { profile, post, "/api/v1/studio/author-profile", (), (request_body = AuthorProfileRequest,), ((status = 200, body = AuthorProfileDto), (status = 201, body = AuthorProfileDto) ) }
declare! { studio_stories, get, "/api/v1/studio/stories", (("cursor" = Option<String>, Query)), (), ((status = 200, body = StudioStoryPage)) }
declare! { new_story, post, "/api/v1/studio/stories", (), (request_body = NewStoryRequest,), ((status = 201, body = StudioStoryDto)) }
declare! { studio_story, get, "/api/v1/studio/stories/{id}", (), (), ((status = 200, body = StudioStoryDto)) }
declare! { patch_story, patch, "/api/v1/studio/stories/{id}", (("If-Match" = String, Header)), (request_body = PatchStoryRequest,), ((status = 200, body = StudioStoryDto)) }
declare! { delete_story, delete, "/api/v1/studio/stories/{id}", (), (), ((status = 204)) }
declare! { submit, post, "/api/v1/studio/stories/{id}/submit", (), (), ((status = 200, body = SubmitDto)) }
declare! { milestones, put, "/api/v1/studio/stories/{id}/milestones", (), (request_body = Vec<MilestoneRequest>,), ((status = 204)) }
declare! { studio_chapters, get, "/api/v1/studio/stories/{id}/chapters", (("state" = Option<String>, Query), ("cursor" = Option<String>, Query)), (), ((status = 200, body = StudioChapterPage)) }
declare! { new_chapter, post, "/api/v1/studio/stories/{id}/chapters", (), (request_body = NewChapterRequest,), ((status = 201, body = StudioChapterDto)) }
declare! { order, put, "/api/v1/studio/stories/{id}/chapters/order", (), (request_body = OrderRequest,), ((status = 204)) }
declare! { studio_chapter, get, "/api/v1/studio/chapters/{id}", (), (), ((status = 200, body = StudioChapterDto)) }
declare! { patch_chapter, patch, "/api/v1/studio/chapters/{id}", (("If-Match" = String, Header)), (request_body = PatchChapterRequest,), ((status = 200, body = SavedDto)) }
declare! { delete_chapter, delete, "/api/v1/studio/chapters/{id}", (), (), ((status = 204)) }
declare! { publish, post, "/api/v1/studio/chapters/{id}/publish", (("If-Match" = String, Header)), (), ((status = 200, body = PublishedDto)) }
declare! { import, post, "/api/v1/studio/stories/{id}/import", (("preview" = Option<bool>, Query), ("confirm" = Option<bool>, Query)), (request_body(content((ImportRequest = "application/json"), (Vec<u8> = "application/octet-stream"))),), ((status = 201, body = CreatedDto), (status = 202, body = ImportIdDto)) }
declare! { import_state, get, "/api/v1/studio/imports/{importId}", (), (), ((status = 200, body = ImportDto)) }
declare! { export, get, "/api/v1/studio/stories/{id}/export", (("format" = Option<String>, Query)), (), ((status = 200, body = Vec<u8>, content_type = "application/octet-stream")) }

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        chapters,
        thread,
        genres,
        tags,
        author,
        profile,
        studio_stories,
        new_story,
        studio_story,
        patch_story,
        delete_story,
        submit,
        milestones,
        studio_chapters,
        new_chapter,
        order,
        studio_chapter,
        patch_chapter,
        delete_chapter,
        publish,
        import,
        import_state,
        export
    ),
    components(schemas(NameDto))
)]
struct Api;

pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/stories/{slug}/chapters", get(ct01_chapters))
        .route("/stories/{slug}/thread", get(ct01_thread))
        .route("/genres", get(ct01_genres))
        .route("/tags/popular", get(ct01_tags))
        .route("/authors/{handle}", get(author))
        .route("/studio/author-profile", post(profile))
        .route("/studio/stories", get(studio_stories).post(new_story))
        .route(
            "/studio/stories/{id}",
            get(studio_story).patch(patch_story).delete(delete_story),
        )
        .route("/studio/stories/{id}/submit", post(submit))
        .route("/studio/stories/{id}/milestones", put(milestones))
        .route(
            "/studio/stories/{id}/chapters",
            get(studio_chapters).post(new_chapter),
        )
        .route("/studio/stories/{id}/chapters/order", put(order))
        .route(
            "/studio/chapters/{id}",
            get(studio_chapter)
                .patch(patch_chapter)
                .delete(delete_chapter),
        )
        .route("/studio/chapters/{id}/publish", post(publish))
        .route("/studio/stories/{id}/import", post(import))
        .route("/studio/imports/{importId}", get(import_state))
        .route("/studio/stories/{id}/export", get(export))
}

async fn ct01_genres(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
) -> Response {
    answer(tree::tree(&state).await, &id)
}

async fn ct01_tags(State(state): State<AppState>, Extension(id): Extension<RequestId>) -> Response {
    answer(tree::popular(&state).await, &id)
}

async fn ct01_thread(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    Path(slug): Path<String>,
) -> Response {
    answer(story_page::thread(&state, &slug).await, &id)
}

async fn ct01_chapters(
    State(state): State<AppState>,
    Extension(id): Extension<RequestId>,
    Path(slug): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    answer(story_page::chapters(&state, &slug, &query).await, &id)
}
