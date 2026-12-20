//! ttvc-api — HTTP server wiring.
//!
//! Startup order: config → logging → database → migrations → router → serve.
//! Every configurable value comes from the environment (see `.env.example`).

use axum::{
    http::{header, Method},
    middleware,
    routing::{delete, get, patch, post},
    Router,
};
use std::{net::SocketAddr, sync::Arc};
use tower_http::cors::{AllowOrigin, CorsLayer};
use ttvc_adapters::PostgresAdapter;
use ttvc_common::{logging, AppConfig};
use ttvc_ports::DbAdapter;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use ttvc_api::{
    middleware::{
        auth::{optional_auth, require_auth},
        rate_limit::{rate_limit, RateLimiter},
        request_id::request_id,
    },
    openapi::ApiDoc,
    routes,
    state::AppState,
};

#[tokio::main]
async fn main() {
    let config = AppConfig::load().unwrap_or_else(|e| {
        eprintln!("Cấu hình lỗi: {e}");
        eprintln!("Hãy copy .env.example thành .env và điền giá trị thật.");
        std::process::exit(1);
    });
    logging::init();

    tracing::info!(
        event = "app.start",
        service = "ttvc-api",
        version = env!("CARGO_PKG_VERSION"),
        "starting"
    );

    // --- database (dialect chosen by DB_DIALECT, default postgres) ---
    let db: Arc<dyn DbAdapter> = match config.db_dialect.as_str() {
        "postgres" => {
            let adapter = PostgresAdapter::connect(&config.database_url)
                .await
                .unwrap_or_else(|e| {
                    eprintln!("Không kết nối được database: {e}");
                    std::process::exit(1);
                });
            adapter.migrate().await.unwrap_or_else(|e| {
                eprintln!("Chạy migration thất bại: {e}");
                std::process::exit(1);
            });
            Arc::new(adapter)
        }
        other => {
            eprintln!("DB_DIALECT '{other}' chưa được hỗ trợ (hiện có: postgres)");
            std::process::exit(1);
        }
    };

    let config = Arc::new(config);
    let state = Arc::new(AppState::new(db, config.clone()));
    let limiter = Arc::new(RateLimiter::new(config.rate_limit_per_minute));

    // --- CORS (allowlist from env, no credentials wildcard) ---
    let origins: Vec<axum::http::HeaderValue> = config
        .cors_origins
        .iter()
        .filter_map(|o| o.parse().ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE]);

    // --- public routes (optional auth: personalizes when a token is present) ---
    let public = Router::new()
        .route("/api/v1/health", get(routes::health::health))
        .route("/api/v1/auth/register", post(routes::auth::register))
        .route("/api/v1/auth/login", post(routes::auth::login))
        .route("/api/v1/auth/refresh", post(routes::auth::refresh))
        .route("/api/v1/auth/logout", post(routes::auth::logout))
        .route("/api/v1/stories", get(routes::stories::list))
        .route("/api/v1/stories/{id}", get(routes::stories::detail))
        .route("/api/v1/stories/{id}/chapters", get(routes::chapters::list))
        .route("/api/v1/chapters/{id}", get(routes::chapters::detail))
        .route("/api/v1/genres", get(routes::genres_tags::list_genres))
        .route("/api/v1/genres/{slug}", get(routes::genres_tags::genre_detail))
        .route("/api/v1/tags/popular", get(routes::genres_tags::popular_tags))
        .route("/api/v1/stories/{id}/comments", get(routes::comments::list_story_comments))
        .route(
            "/api/v1/paragraphs/{pid}/comments",
            get(routes::comments::list_paragraph_comments),
        )
        .route("/api/v1/stories/{id}/rating", get(routes::interactions::rating_stats))
        .route("/api/v1/rankings/views", get(routes::rankings::by_views))
        .route("/api/v1/rankings/ratings", get(routes::rankings::by_ratings))
        .layer(middleware::from_fn_with_state(state.clone(), optional_auth));

    // --- protected routes (valid Bearer token required) ---
    let protected = Router::new()
        .route("/api/v1/auth/me", get(routes::auth::me))
        .route("/api/v1/stories", post(routes::stories::create))
        .route(
            "/api/v1/stories/{id}",
            patch(routes::stories::update),
        )
        .route("/api/v1/stories/{id}/submit", post(routes::stories::submit))
        .route("/api/v1/stories/{id}/chapters", post(routes::chapters::create))
        .route(
            "/api/v1/stories/{id}/tags",
            post(routes::genres_tags::set_tags),
        )
        .route(
            "/api/v1/stories/{id}/tags/{tag}",
            delete(routes::genres_tags::remove_tag),
        )
        .route(
            "/api/v1/stories/{id}/comments",
            post(routes::comments::create_comment),
        )
        .route(
            "/api/v1/comments/{id}",
            delete(routes::comments::hide_comment),
        )
        .route("/api/v1/stories/{id}/like", post(routes::interactions::like))
        .route("/api/v1/stories/{id}/rate", post(routes::interactions::rate))
        .route(
            "/api/v1/stories/{id}/favorite",
            post(routes::interactions::favorite),
        )
        .route("/api/v1/studio/stories", get(routes::studio::my_stories))
        .route("/api/v1/studio/stats", get(routes::studio::stats))
        .route("/api/v1/admin/reports", get(routes::admin::list_reports))
        .route(
            "/api/v1/admin/reports/{id}/resolve",
            post(routes::admin::resolve_report),
        )
        .route("/api/v1/admin/users", get(routes::admin::list_users))
        .route(
            "/api/v1/admin/users/{id}/role",
            patch(routes::admin::set_role),
        )
        .route("/api/v1/admin/users/{id}/ban", post(routes::admin::ban_user))
        .route("/api/v1/uploads", post(routes::uploads::upload))
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));

    let app = Router::new()
        .merge(public)
        .merge(protected)
        .merge(SwaggerUi::new("/api-docs").url("/api-docs/openapi.json", ApiDoc::openapi()))
        .layer(middleware::from_fn(request_id))
        .layer(middleware::from_fn_with_state(limiter, rate_limit))
        .layer(cors)
        .with_state(state);

    let addr: SocketAddr = format!("{}:{}", config.api_host, config.api_port)
        .parse()
        .unwrap_or_else(|_| {
            eprintln!("API_HOST/API_PORT không hợp lệ");
            std::process::exit(1);
        });
    tracing::info!(event = "app.listening", %addr, "listening");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap_or_else(|e| {
        eprintln!("Không bind được {addr}: {e}");
        std::process::exit(1);
    });
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap_or_else(|e| {
        eprintln!("Server lỗi: {e}");
        std::process::exit(1);
    });
}
