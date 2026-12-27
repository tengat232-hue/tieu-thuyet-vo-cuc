//! `login` part: CSRF cookie, log in, log out (ID-01; Release 0.9 step 3).
//! Left out in 0.9: 2FA ticket, captcha, known-device cookie, throttling
//! beyond the platform `auth` rate class.

use axum::Json;
use axum::Router;
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use kernel::{AppError, RequestId};
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use uuid::Uuid;

use crate::api::accounts;
use crate::api::dto::{LoginRequest, LoginResponse};

fn with_cookies(mut response: Response, cookies: Vec<String>) -> Response {
    for cookie in cookies {
        if let Ok(value) = header::HeaderValue::from_str(&cookie) {
            response.headers_mut().append(header::SET_COOKIE, value);
        }
    }
    response
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/csrf",
    responses((status = 204, description = "Sets the CSRF cookie"))
)]
pub async fn csrf(State(state): State<AppState>) -> Response {
    with_cookies(
        StatusCode::NO_CONTENT.into_response(),
        vec![accounts::csrf_cookie(&state)],
    )
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginRequest,
    responses((status = 200, description = "Logged in; session cookie set", body = LoginResponse))
)]
pub async fn login(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Response {
    match login_inner(&state, &headers, body).await {
        Ok(cookies) => with_cookies(
            Json(LoginResponse {
                mfa_required: false,
                mfa_ticket: None,
            })
            .into_response(),
            cookies,
        ),
        Err(err) => error_response(&err, &request_id),
    }
}

async fn login_inner(
    state: &AppState,
    headers: &HeaderMap,
    body: LoginRequest,
) -> Result<Vec<String>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        status: String,
        password_hash: Option<String>,
    }
    // The field is the e-mail address (ID-01); a handle is accepted too, so
    // the seeded demo accounts can sign in as `docgia` and the like.
    let identifier = body.email.trim().to_lowercase();
    let mut conn = state
        .db
        .pool()
        .acquire()
        .await
        .map_err(crate::api::db_err)?;
    let row: Option<Row> = sqlx::query_as(
        "select u.id, u.status, c.password_hash \
         from identity.users u \
         left join identity.credentials c on c.user_id = u.id \
         where u.email = $1::citext or u.handle = $1::citext",
    )
    .bind(&identifier)
    .fetch_optional(&mut *conn)
    .await
    .map_err(crate::api::db_err)?;
    // Unknown account and wrong password look the same and cost the same.
    let ok = accounts::verify_password(
        body.password,
        row.as_ref().and_then(|r| r.password_hash.clone()),
    )
    .await?;
    let Some(row) = row.filter(|_| ok) else {
        return Err(AppError {
            status: 401,
            ..AppError::forbidden("auth.invalid_credentials")
        });
    };
    // Only the correct password reveals a sanction (ID-01).
    match row.status.as_str() {
        "active" | "unverified" => {}
        "suspended" => return Err(AppError::forbidden("auth.account_suspended")),
        "banned" => return Err(AppError::forbidden("auth.account_banned")),
        _ => return Err(AppError::forbidden("auth.account_deleted")),
    }
    // Rotation: the old session of this browser ends (ID-01).
    if let Some(old) = accounts::session_token(state, headers) {
        accounts::revoke_session(&mut conn, &old).await?;
    }
    let token = accounts::create_session(&mut conn, row.id).await?;
    Ok(vec![
        accounts::session_cookie(state, &token),
        accounts::logged_in_cookie(state),
        accounts::csrf_cookie(state),
    ])
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    responses((status = 204, description = "Session deleted; cookies cleared"))
)]
pub async fn logout(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = accounts::session_token(&state, &headers) {
        let revoked = async {
            let mut conn = state
                .db
                .pool()
                .acquire()
                .await
                .map_err(crate::api::db_err)?;
            accounts::revoke_session(&mut conn, &token).await
        };
        if let Err(err) = revoked.await {
            return error_response(&err, &request_id);
        }
    }
    with_cookies(
        StatusCode::NO_CONTENT.into_response(),
        accounts::cleared_cookies(&state),
    )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(csrf, login, logout),
    components(schemas(LoginRequest, LoginResponse))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/auth/csrf", get(csrf))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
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
