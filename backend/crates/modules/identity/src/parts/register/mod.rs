//! `register` part (ID-02; Release 0.9 step 3). E-mail confirmation is left
//! out on purpose in 0.9, so the verify routes stay `not_built` and a new
//! account is `unverified` but can log in (ID-01). Captcha is also left out;
//! the field is accepted and ignored. 0.9 must never be opened to the public.

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use kernel::{AppError, RequestId};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use uuid::Uuid;

use crate::api::accounts;
use crate::api::dto::{RegisterRequest, VerifyEmailRequest};
use crate::api::{db_err, normalize_email, valid_handle};

fn invalid(code: &'static str, field: &str, message: &'static str) -> AppError {
    let mut fields = BTreeMap::new();
    fields.insert(field.to_owned(), message);
    AppError::invalid(code, fields)
}

fn valid_email(email: &str) -> bool {
    let mut parts = email.split('@');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(local), Some(domain), None) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && email.len() <= 254
                && !email.chars().any(char::is_whitespace)
        }
        _ => false,
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    request_body = RegisterRequest,
    responses((status = 201, description = "Account created and logged in"))
)]
pub async fn register(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(body): Json<RegisterRequest>,
) -> Response {
    match register_inner(&state, body).await {
        Ok(cookies) => {
            let mut response = StatusCode::CREATED.into_response();
            for cookie in cookies {
                if let Ok(value) = header::HeaderValue::from_str(&cookie) {
                    response.headers_mut().append(header::SET_COOKIE, value);
                }
            }
            response
        }
        Err(err) => error_response(&err, &request_id),
    }
}

async fn register_inner(state: &AppState, body: RegisterRequest) -> Result<Vec<String>, AppError> {
    if !body.consent {
        return Err(invalid(
            "auth.consent_required",
            "consent",
            "Bạn cần đồng ý điều khoản để tạo tài khoản.",
        ));
    }
    let email = normalize_email(&body.email);
    if !valid_email(&email) {
        return Err(invalid(
            "auth.email_invalid",
            "email",
            "Địa chỉ email không hợp lệ.",
        ));
    }
    let handle = body.handle.trim().to_lowercase();
    if !valid_handle(&handle) {
        return Err(invalid(
            "auth.handle_invalid",
            "handle",
            "Tên đăng nhập gồm 3-24 ký tự a-z, 0-9 và dấu gạch dưới.",
        ));
    }
    accounts::password_policy(&body.password)?;
    let hash = accounts::hash_password(body.password).await?;

    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let email_taken: bool =
        sqlx::query_scalar("select exists (select 1 from identity.users where email = $1::citext)")
            .bind(&email)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
    if email_taken {
        return Err(AppError::conflict("auth.email_taken"));
    }
    let handle_taken: bool = sqlx::query_scalar(
        "select exists (select 1 from identity.users where handle = $1::citext)",
    )
    .bind(&handle)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    if handle_taken {
        return Err(AppError::conflict("auth.handle_taken"));
    }

    let user_id = Uuid::now_v7();
    let mut tx = sqlx::Connection::begin(&mut *conn).await.map_err(db_err)?;
    sqlx::query(
        "insert into identity.users \
         (id, handle, email, display_name, status, consent_at, consent_version) \
         values ($1, $2, $3, $2, 'unverified', now(), '0.9')",
    )
    .bind(user_id)
    .bind(&handle)
    .bind(&email)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query("insert into identity.credentials (user_id, password_hash) values ($1, $2)")
        .bind(user_id)
        .bind(&hash)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    // Every new account starts as a reader; author/admin are granted, never
    // chosen at registration (the backend checks the role on every write).
    sqlx::query(
        "insert into identity.user_roles (user_id, role_id) \
         select $1, id from identity.roles where key = 'reader'",
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    let token = accounts::create_session(&mut tx, user_id).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(vec![
        accounts::session_cookie(state, &token),
        accounts::logged_in_cookie(state),
        accounts::csrf_cookie(state),
    ])
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email",
    request_body = VerifyEmailRequest,
    responses((status = 204, description = "Declared, not built (left out in 0.9)"))
)]
pub async fn verify_email(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.register"), &request_id)
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/verify-email/resend",
    responses((status = 204, description = "Declared, not built (left out in 0.9)"))
)]
pub async fn resend_verify_email(Extension(request_id): Extension<RequestId>) -> Response {
    error_response(&platform::not_built("identity.register"), &request_id)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(register, verify_email, resend_verify_email),
    components(schemas(RegisterRequest, VerifyEmailRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/auth/register", post(register))
        .route("/auth/verify-email", post(verify_email))
        .route("/auth/verify-email/resend", post(resend_verify_email))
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
