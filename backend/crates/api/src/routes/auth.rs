//! Auth routes: register, login, refresh rotation, logout, me.

use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use std::sync::Arc;
use ttvc_app::auth;
use ttvc_common::AppConfig;

use crate::{
    dto::{AuthResponse, LoginRequest, RefreshResponse, RegisterRequest, UserResponse},
    error::{ApiError, ApiResult, RequestId},
    middleware::auth::Auth,
    state::AppState,
};

fn refresh_cookie_value(plain: &str, max_age_days: i64, config: &AppConfig) -> String {
    let max_age = max_age_days * 24 * 3600;
    let secure = if config.cookie_secure { "; Secure" } else { "" };
    format!("refresh_token={plain}; HttpOnly; Path=/; SameSite=Lax; Max-Age={max_age}{secure}")
}

fn cleared_cookie_value(config: &AppConfig) -> String {
    let secure = if config.cookie_secure { "; Secure" } else { "" };
    format!("refresh_token=; HttpOnly; Path=/; SameSite=Lax; Max-Age=0{secure}")
}

fn read_refresh_cookie(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    cookie
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("refresh_token="))
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

fn with_cookie(body: impl IntoResponse, set_cookie: String, status: StatusCode) -> Response {
    let mut res = (status, body).into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        set_cookie.parse().unwrap_or_else(|_| {
            // Fallback: header values we build are always valid; this is unreachable.
            header::HeaderValue::from_static("")
        }),
    );
    res
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    tag = "auth",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Registered", body = AuthResponse),
        (status = 400, description = "Invalid input"),
        (status = 409, description = "Email already registered")
    )
)]
pub async fn register(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Json(body): Json<RegisterRequest>,
) -> ApiResult<Response> {
    let (user, _is_admin) = auth::register(
        &state.db,
        auth::RegisterInput {
            email: body.email,
            password: body.password,
            display_name: body.display_name,
        },
    )
    .await
    .map_err(|e| ApiError(req_id.clone(), e))?;

    let access_token = ttvc_app::tokens::issue_access_token(&user, &state.config)
        .map_err(|e| ApiError(req_id.clone(), e))?;
    let refresh = ttvc_app::tokens::issue_refresh_token(&state.config);
    state
        .db
        .store_refresh_token(user.id, &refresh.hash, refresh.expires_at)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;

    let res_body = Json(AuthResponse {
        access_token,
        user: UserResponse::from(user),
    });
    let cookie = refresh_cookie_value(
        &refresh.plain,
        state.config.jwt_refresh_ttl_days,
        &state.config,
    );
    Ok(with_cookie(res_body, cookie, StatusCode::CREATED))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Logged in", body = AuthResponse),
        (status = 401, description = "Bad credentials")
    )
)]
pub async fn login(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Json(body): Json<LoginRequest>,
) -> ApiResult<Response> {
    let out = auth::login(&state.db, &state.config, &body.email, &body.password)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    let res_body = Json(AuthResponse {
        access_token: out.access_token,
        user: UserResponse::from(out.user),
    });
    let cookie = refresh_cookie_value(
        &out.refresh.plain,
        state.config.jwt_refresh_ttl_days,
        &state.config,
    );
    Ok(with_cookie(res_body, cookie, StatusCode::OK))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/refresh",
    tag = "auth",
    responses(
        (status = 200, description = "Token rotated", body = RefreshResponse),
        (status = 401, description = "Invalid refresh token")
    )
)]
pub async fn refresh(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let plain = read_refresh_cookie(&headers)
        .ok_or_else(|| ApiError(req_id.clone(), ttvc_domain::AppError::Unauthorized))?;
    let out = auth::refresh(&state.db, &state.config, &plain)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?;
    let res_body = Json(RefreshResponse {
        access_token: out.access_token,
    });
    let cookie = refresh_cookie_value(
        &out.refresh.plain,
        state.config.jwt_refresh_ttl_days,
        &state.config,
    );
    Ok(with_cookie(res_body, cookie, StatusCode::OK))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "auth",
    responses((status = 204, description = "Logged out"))
)]
pub async fn logout(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    headers: HeaderMap,
) -> ApiResult<Response> {
    // Idempotent: unknown/missing cookies are still "logged out".
    if let Some(plain) = read_refresh_cookie(&headers) {
        auth::logout(&state.db, &plain)
            .await
            .map_err(|e| ApiError(req_id.clone(), e))?;
    }
    let cookie = cleared_cookie_value(&state.config);
    Ok(with_cookie((), cookie, StatusCode::NO_CONTENT))
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "auth",
    responses(
        (status = 200, description = "Current user", body = UserResponse),
        (status = 401, description = "Not authenticated")
    )
)]
pub async fn me(
    State(state): State<Arc<AppState>>,
    req_id: RequestId,
    Auth(actor): Auth,
) -> ApiResult<Json<UserResponse>> {
    let user = state
        .db
        .find_user_by_id(actor.user_id)
        .await
        .map_err(|e| ApiError(req_id.clone(), e))?
        .ok_or_else(|| ApiError(req_id.clone(), ttvc_domain::AppError::Unauthorized))?;
    Ok(Json(UserResponse::from(user)))
}
