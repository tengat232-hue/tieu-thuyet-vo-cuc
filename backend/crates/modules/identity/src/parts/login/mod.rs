//! `login` part (ID-01): `GET /auth/csrf`, `POST /auth/login`,
//! `POST /auth/logout`.

use std::fmt::Write as _;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post};
use governance::api::{Flag, enabled};
use kernel::{Actor, AppError, RequestId, Timestamp, UserId};
use platform::http::{ClientIp, error_response, request_id};
use platform::{AppState, ModuleDef};
use sqlx::Acquire as _;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{LoginRequest, LoginResponse};
use crate::api::normalize_email;
use crate::parts::password::{Attempt, Prefix, attempt, normalize, verify};
use crate::parts::sessions::{
    CSRF_COOKIE, DEVICE_COOKIE, LOGGED_IN_COOKIE, SESSION_COOKIE, base64url, cookie_value, create,
    device_cookie, forget_token, forget_user, is_known_device, not_ready, random_bytes, ticket,
    token_bytes, token_hash,
};

fn cookie(name: &str, value: &str, max_age: Option<u64>, http_only: bool) -> HeaderValue {
    let mut text = format!("{name}={value}; Path=/; Secure; SameSite=Lax");
    if let Some(max_age) = max_age {
        let _ = write!(text, "; Max-Age={max_age}");
    }
    if http_only {
        text.push_str("; HttpOnly");
    }
    HeaderValue::from_str(&text).expect("a cookie value of base64url")
}

fn answer(request_id: &RequestId, error: &AppError, retry_after: Option<u64>) -> Response {
    let mut response = error_response(error, request_id);
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    if let Some(wait) = retry_after {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(wait));
    }
    response
}

fn simple(code: &'static str, status: u16) -> AppError {
    AppError {
        code,
        status,
        fields: None,
        source: None,
        details: None,
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/auth/csrf",
    responses((status = 204, description = "A new token against CSRF, as a cookie"))
)]
pub async fn csrf() -> Response {
    let token = base64url(&random_bytes::<32>());
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .append(header::SET_COOKIE, cookie(CSRF_COOKIE, &token, None, false));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

#[derive(sqlx::FromRow)]
struct Account {
    id: Uuid,
    status: String,
    suspended_until: Option<OffsetDateTime>,
    deleted_at: Option<OffsetDateTime>,
    email_verified_at: Option<OffsetDateTime>,
    totp_enabled_at: Option<OffsetDateTime>,
    password_version: i32,
    password_hash: Option<String>,
}

enum Outcome {
    /// A session (or a ticket, with 2FA); restore the account first when
    /// a status is named.
    Proceed(Option<&'static str>),
    Suspended(Option<OffsetDateTime>, bool),
    Banned,
    /// The password was right and the account is gone for good.
    Gone,
}

fn outcome(account: &Account, now: OffsetDateTime) -> Outcome {
    let deleted = account.deleted_at.is_some() || account.status == "deleted";
    if account.status == "banned" {
        return if account
            .deleted_at
            .is_some_and(|at| at + Duration::from_hours(24 * 30) < now)
        {
            Outcome::Gone
        } else {
            Outcome::Banned
        };
    }
    if deleted {
        let Some(at) = account.deleted_at else {
            return Outcome::Gone;
        };
        if at + Duration::from_hours(24 * 30) < now {
            return Outcome::Gone;
        }
        if account.suspended_until.is_some_and(|until| until > now) {
            return Outcome::Suspended(account.suspended_until, true);
        }
        return Outcome::Proceed(Some(restored(account)));
    }
    if account.status == "suspended" && account.suspended_until.is_none_or(|until| until > now) {
        return Outcome::Suspended(account.suspended_until, false);
    }
    Outcome::Proceed((account.status == "suspended").then(|| restored(account)))
}

fn restored(account: &Account) -> &'static str {
    if account.email_verified_at.is_some() {
        "active"
    } else {
        "unverified"
    }
}

/// Puts a returning account back, in the caller's transaction.
async fn restore(conn: &mut sqlx::PgConnection, user: Uuid, status: &str) -> Result<(), AppError> {
    sqlx::query(
        "update identity.users
         set status = $2, deleted_at = null,
             suspended_until = case when $2 = 'suspended'
                                    then suspended_until else null end
         where id = $1",
    )
    .bind(user)
    .bind(status)
    .execute(&mut *conn)
    .await
    .map_err(|_| not_ready())?;
    Ok(())
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginRequest,
    responses((status = 200, description = "Logged in, or a ticket for the second factor", body = LoginResponse))
)]
pub async fn login(State(state): State<AppState>, request: Request) -> Response {
    let head = match parse(request).await {
        Ok(head) => head,
        Err(response) => return response,
    };
    let Head {
        rid,
        ip,
        prefix,
        device,
        old_session,
        user_agent,
        body,
    } = head;
    let account_key = normalize_email(&normalize(&body.email));
    let password = normalize(&body.password);
    let now = state.clock.now();

    let Ok((account, captcha_flag)) = load_account(&state, &account_key).await else {
        return answer(&rid, &not_ready(), None);
    };

    let known = account.as_ref().is_some_and(|account| {
        is_known_device(
            &state,
            device.as_deref(),
            UserId::from_uuid(account.id),
            account.password_version,
        )
    });
    let (attempt, captcha_needed) = match attempt(&account_key, prefix, known, now) {
        Ok(attempt) => attempt,
        Err((error, wait)) => return answer(&rid, &error, Some(wait)),
    };
    let stored = account
        .as_ref()
        .and_then(|account| account.password_hash.clone());
    let right = match check(
        &state,
        captcha_needed && captcha_flag,
        body.captcha.as_deref(),
        ip,
        password,
        stored,
    )
    .await
    {
        Ok(right) => right,
        Err((error, wait)) => {
            drop(attempt);
            return answer(&rid, &error, wait);
        }
    };
    let Some(account) = account.filter(|_| right) else {
        attempt.fail(state.clock.now());
        return answer(&rid, &simple("auth.bad_credentials", 401), None);
    };
    let user = UserId::from_uuid(account.id);
    match outcome(&account, now.as_offset()) {
        Outcome::Gone => {
            attempt.fail(state.clock.now());
            answer(&rid, &simple("auth.bad_credentials", 401), None)
        }
        Outcome::Banned => {
            attempt.right(now);
            let error =
                simple("auth.banned", 403).with_details(serde_json::json!({ "reason": null }));
            answer(&rid, &error, None)
        }
        Outcome::Suspended(until, restore_first) => {
            if restore_first
                && let Err(error) = restore_account(&state, account.id, "suspended").await
            {
                drop(attempt);
                return answer(&rid, &error, None);
            }
            attempt.right(now);
            let until = until.map(Timestamp::from_offset);
            let error = simple("auth.suspended", 403)
                .with_details(serde_json::json!({ "reason": null, "until": until }));
            answer(&rid, &error, None)
        }
        Outcome::Proceed(restore_to) => {
            proceed(
                &state,
                &rid,
                &account,
                user,
                restore_to,
                attempt,
                Proceed {
                    prefix,
                    ip,
                    old_session,
                    user_agent,
                    now,
                },
            )
            .await
        }
    }
}

struct Head {
    rid: RequestId,
    ip: std::net::IpAddr,
    prefix: Prefix,
    device: Option<String>,
    old_session: Option<String>,
    user_agent: Option<String>,
    body: LoginRequest,
}

async fn parse(request: Request) -> Result<Head, Response> {
    let rid = request_id(request.extensions());
    let ip = request
        .extensions()
        .get::<ClientIp>()
        .map_or(std::net::IpAddr::from([127, 0, 0, 1]), |ip| ip.0);
    let device = cookie_value(request.headers(), DEVICE_COOKIE);
    let old_session = cookie_value(request.headers(), SESSION_COOKIE);
    let user_agent = request
        .headers()
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let (_parts, body) = request.into_parts();
    let bad = || answer(&rid, &simple("server.bad_request", 400), None);
    let bytes = axum::body::to_bytes(body, 65_536)
        .await
        .map_err(|_| bad())?;
    let body = serde_json::from_slice::<LoginRequest>(&bytes).map_err(|_| bad())?;
    Ok(Head {
        rid,
        ip,
        prefix: Prefix::of(ip),
        device,
        old_session,
        user_agent,
        body,
    })
}

/// Captcha first, then exactly one hash. An error carries its
/// `Retry-After`, if any.
async fn check(
    state: &AppState,
    captcha_needed: bool,
    captcha: Option<&str>,
    ip: std::net::IpAddr,
    password: String,
    stored: Option<String>,
) -> Result<bool, (AppError, Option<u64>)> {
    if captcha_needed {
        let passed = match captcha {
            Some(token) if !token.is_empty() => {
                state.ports.captcha.verify(token, ip).await == Ok(true)
            }
            _ => false,
        };
        if !passed {
            return Err((simple("auth.captcha_required", 403), None));
        }
    }
    match verify(password, stored).await {
        Ok(right) => Ok(right),
        Err(error) if error.code == "auth.busy" => Err((error, Some(2))),
        Err(_) => Err((not_ready(), None)),
    }
}

/// The account and the captcha flag, in the same number of queries
/// whether the account exists or not; no connection is held while hashing.
async fn load_account(
    state: &AppState,
    account_key: &str,
) -> Result<(Option<Account>, bool), AppError> {
    let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
    let account: Option<Account> = sqlx::query_as(
        "select u.id, u.status, u.suspended_until, u.deleted_at,
                u.email_verified_at, u.totp_enabled_at, u.password_version,
                c.password_hash
         from identity.users u
         left join identity.credentials c on c.user_id = u.id
         where lower(u.email::text) = $1",
    )
    .bind(account_key)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| not_ready())?;
    let captcha_flag = enabled(&mut conn, Flag::Captcha)
        .await
        .map_err(|_| not_ready())?;
    Ok((account, captcha_flag))
}

async fn restore_account(state: &AppState, user: Uuid, status: &str) -> Result<(), AppError> {
    let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
    let mut tx = conn.begin().await.map_err(|_| not_ready())?;
    restore(&mut tx, user, status).await?;
    tx.commit().await.map_err(|_| not_ready())?;
    forget_user(UserId::from_uuid(user));
    Ok(())
}

struct Proceed {
    prefix: Prefix,
    ip: std::net::IpAddr,
    old_session: Option<String>,
    user_agent: Option<String>,
    now: Timestamp,
}

async fn proceed(
    state: &AppState,
    rid: &RequestId,
    account: &Account,
    user: UserId,
    restore_to: Option<&'static str>,
    attempt: Attempt,
    how: Proceed,
) -> Response {
    if account.totp_enabled_at.is_some() {
        let Some(ticket) = ticket(state, user, how.prefix, how.now) else {
            drop(attempt);
            return answer(rid, &not_ready(), None);
        };
        if let Some(status) = restore_to
            && let Err(error) = restore_account(state, account.id, status).await
        {
            drop(attempt);
            return answer(rid, &error, None);
        }
        attempt.right(how.now);
        return logged_in(true, Some(ticket), &[]);
    }
    let Some(device) = device_cookie(state, user, account.password_version) else {
        drop(attempt);
        return answer(rid, &not_ready(), None);
    };
    let session = async {
        let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
        let mut tx = conn.begin().await.map_err(|_| not_ready())?;
        if let Some(status) = restore_to {
            restore(&mut tx, account.id, status).await?;
        }
        if let Some(old) = how.old_session.as_deref().and_then(token_bytes) {
            sqlx::query("delete from identity.sessions where token_hash = $1")
                .bind(token_hash(&old))
                .execute(&mut *tx)
                .await
                .map_err(|_| not_ready())?;
        }
        let token = create(&mut tx, user, how.now, how.ip, how.user_agent.as_deref()).await?;
        tx.commit().await.map_err(|_| not_ready())?;
        Ok::<String, AppError>(token)
    }
    .await;
    let token = match session {
        Ok(token) => token,
        Err(error) => {
            drop(attempt);
            return answer(rid, &error, None);
        }
    };
    if let Some(old) = how.old_session.as_deref().and_then(token_bytes) {
        forget_token(&token_hash(&old));
    }
    if restore_to.is_some() {
        forget_user(user);
    }
    attempt.right(how.now);
    let cookies = [
        cookie(SESSION_COOKIE, &token, Some(90 * 86_400), true),
        cookie(LOGGED_IN_COOKIE, "1", Some(90 * 86_400), false),
        cookie(DEVICE_COOKIE, &device, Some(365 * 86_400), true),
    ];
    logged_in(false, None, &cookies)
}

fn logged_in(mfa_required: bool, mfa_ticket: Option<String>, cookies: &[HeaderValue]) -> Response {
    let mut response = Json(LoginResponse {
        mfa_required,
        mfa_ticket,
    })
    .into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    for cookie in cookies {
        response
            .headers_mut()
            .append(header::SET_COOKIE, cookie.clone());
    }
    response
}

fn cleared() -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().append(
        header::SET_COOKIE,
        cookie(SESSION_COOKIE, "", Some(0), true),
    );
    response.headers_mut().append(
        header::SET_COOKIE,
        cookie(LOGGED_IN_COOKIE, "", Some(0), false),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    responses((status = 204, description = "This session is over"))
)]
pub async fn logout(State(state): State<AppState>, request: Request) -> Response {
    let rid = request_id(request.extensions());
    let signed_in = matches!(
        request.extensions().get::<Actor>(),
        Some(Actor::User { .. })
    );
    let token =
        cookie_value(request.headers(), SESSION_COOKIE).and_then(|token| token_bytes(&token));
    let Some(bytes) = token else {
        // The access table calls this a session route: a signed-in actor
        // is never refused, even without the cookie in hand.
        return if signed_in {
            cleared()
        } else {
            answer(&rid, &simple("auth.required", 401), None)
        };
    };
    let hash = token_hash(&bytes);
    let deleted = async {
        let mut conn = state.db.acquire().await.map_err(|_| not_ready())?;
        sqlx::query("delete from identity.sessions where token_hash = $1")
            .bind(&hash)
            .execute(&mut *conn)
            .await
            .map_err(|_| not_ready())
            .map(|done| done.rows_affected())
    }
    .await;
    match deleted {
        Err(error) => answer(&rid, &error, None),
        Ok(0) if !signed_in => answer(&rid, &simple("auth.required", 401), None),
        Ok(_) => {
            forget_token(&hash);
            cleared()
        }
    }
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
        error_codes: &["auth.captcha_required", "auth.busy"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, path: &str) -> StatusCode {
        let uri = path
            .replace("{id}", "00000000-0000-4000-8000-000000000001")
            .replace("{key}", "comments");
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    /// CN-01 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new())
            .layer(axum::Extension(RequestId("cn01-test".to_owned())))
            .with_state(state);
        status(&app, "GET", "/auth/csrf").await;
        status(&app, "POST", "/auth/login").await;
        status(&app, "POST", "/auth/logout").await;
        let document = serde_json::to_value(openapi()).unwrap();
        let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (path, item) in document["paths"].as_object().into_iter().flatten() {
            for method in ["get", "put", "post", "delete", "patch"] {
                if item[method].is_object() {
                    declared
                        .entry(path.clone())
                        .or_default()
                        .insert(method.to_owned());
                }
            }
        }
        let mut expected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        expected
            .entry("/api/v1/auth/csrf".to_owned())
            .or_default()
            .insert("get".to_owned());
        expected
            .entry("/api/v1/auth/login".to_owned())
            .or_default()
            .insert("post".to_owned());
        expected
            .entry("/api/v1/auth/logout".to_owned())
            .or_default()
            .insert("post".to_owned());
        assert_eq!(declared, expected);
    }
}
