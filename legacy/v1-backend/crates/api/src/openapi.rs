//! OpenAPI 3.1 document, served at `/api-docs` (Swagger UI) and
//! `/api-docs/openapi.json`.

use utoipa::OpenApi;

use crate::dto::*;
use crate::routes::*;

#[derive(OpenApi)]
#[openapi(
    paths(
        health::health,
        auth::register,
        auth::login,
        auth::refresh,
        auth::logout,
        auth::me,
        stories::list,
        stories::create,
        stories::detail,
        stories::update,
        stories::submit,
        chapters::list,
        chapters::create,
        chapters::detail,
        genres_tags::list_genres,
        genres_tags::genre_detail,
        genres_tags::popular_tags,
        genres_tags::set_tags,
        genres_tags::remove_tag,
        comments::list_story_comments,
        comments::create_comment,
        comments::list_paragraph_comments,
        comments::hide_comment,
        interactions::like,
        interactions::rate,
        interactions::rating_stats,
        interactions::favorite,
        rankings::by_views,
        rankings::by_ratings,
        studio::my_stories,
        studio::stats,
        admin::list_reports,
        admin::resolve_report,
        admin::list_users,
        admin::set_role,
        admin::ban_user,
        uploads::upload,
    ),
    components(schemas(
        RegisterRequest, LoginRequest, UserResponse, AuthResponse, RefreshResponse,
        CreateStoryRequest, UpdateStoryRequest, StoryResponse,
        CreateChapterRequest, ChapterResponse, ChapterDetailResponse, ParagraphResponse,
        GenreResponse, GenreChildResponse, TagResponse, SetTagsRequest,
        CreateCommentRequest, CommentResponse,
        RateRequest, RatingStatsResponse, LikeResponse, FavoriteRequest,
        DayViewsResponse, StudioStatsResponse,
        ReportResponse, ResolveReportRequest, SetRoleRequest, BanRequest,
    )),
    tags(
        (name = "system", description = "Health checks"),
        (name = "auth", description = "Authentication"),
        (name = "stories", description = "Story CRUD"),
        (name = "chapters", description = "Chapters & reading"),
        (name = "taxonomy", description = "Genres & tags"),
        (name = "comments", description = "Paragraph & story comments"),
        (name = "interactions", description = "Likes, ratings, favorites"),
        (name = "rankings", description = "Public rankings"),
        (name = "studio", description = "Author studio"),
        (name = "admin", description = "Moderation & administration"),
        (name = "uploads", description = "Media upload (stub)"),
    ),
    info(
        title = "Tiểu Thuyết Vô Cực API",
        version = "1.0.0",
        description = "API đọc & xuất bản truyện: độc giả, tác giả, moderator, admin.",
    )
)]
pub struct ApiDoc;
