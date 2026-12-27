//! Accounts for Release 0.9 step 3 (issue #365), following ID-01/ID-02:
//! Argon2id passwords, opaque server-side sessions (only the SHA-256 of the
//! token is stored), role capabilities from the seeded tables.
//!
//! Left out on purpose in 0.9 (never public): e-mail confirmation, password
//! reset by e-mail, 2FA, leaving, sanctions, captcha, login throttling
//! beyond the platform rate limits, and the common-password list.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use argon2::password_hash::{PasswordHash, PasswordHasher as _, PasswordVerifier as _, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::http::HeaderMap;
use kernel::{Actor, AppError, Capability, CapabilitySet, RoleKey, Timestamp, UserId};
use platform::AppState;
use rand::RngCore as _;
use sha2::{Digest as _, Sha256};
use sqlx::PgConnection;
use uuid::Uuid;

use super::dto::MeDto;
use super::{SessionToken, db_err};

/// BACKEND section 4: Argon2id, 19 MiB, 2 iterations, parallelism 1.
fn argon2() -> Argon2<'static> {
    let params = Params::new(19 * 1024, 2, 1, None).expect("OWASP baseline params are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// At most 4 hashes at once (BACKEND section 4), so a login burst cannot
/// exhaust CPU/RAM. Extra callers wait; the platform rate limit bounds them.
fn hash_places() -> &'static tokio::sync::Semaphore {
    static PLACES: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    PLACES.get_or_init(|| tokio::sync::Semaphore::new(4))
}

/// 8-128 characters (ID-01). The common-password list is left out in 0.9.
pub fn password_policy(password: &str) -> Result<(), AppError> {
    let count = password.chars().count();
    if (8..=128).contains(&count) {
        Ok(())
    } else {
        let mut fields = BTreeMap::new();
        fields.insert("password".to_owned(), "Mật khẩu cần 8-128 ký tự.");
        Err(AppError::invalid("auth.password_weak", fields))
    }
}

pub async fn hash_password(password: String) -> Result<String, AppError> {
    let _place = hash_places()
        .acquire()
        .await
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
        argon2()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|e| AppError::internal(anyhow::anyhow!("hash password: {e}")))
    })
    .await
    .map_err(|e| AppError::internal(anyhow::Error::from(e)))?
}

/// A real Argon2id hash of a random-looking string, so an unknown account
/// costs the same work as a wrong password (ID-01).
const DUMMY_HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRmb3JkdW1teQ$RdescudvJCsgt3ub+b+dWRWJTmaaJObG";

pub async fn verify_password(password: String, stored: Option<String>) -> Result<bool, AppError> {
    let _place = hash_places()
        .acquire()
        .await
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    tokio::task::spawn_blocking(move || {
        let stored = stored.as_deref().unwrap_or(DUMMY_HASH);
        let Ok(parsed) = PasswordHash::new(stored) else {
            return false;
        };
        argon2()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
    .await
    .map_err(|e| AppError::internal(anyhow::Error::from(e)))
}

fn random_token() -> String {
    // Base64url without padding, written out to avoid a new dependency.
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0_u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(43);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for shift in [18, 12, 6, 0] {
            if out.len() < 43 {
                out.push(ALPHABET[((n >> shift) & 63) as usize] as char);
            }
        }
    }
    out
}

fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A new session for `user`: 30 days idle, 90 days absolute (ADR-006).
/// Returns the cookie token; the database holds only its SHA-256.
pub async fn create_session(conn: &mut PgConnection, user: Uuid) -> Result<SessionToken, AppError> {
    let token = random_token();
    sqlx::query(
        "insert into identity.sessions \
         (id, user_id, token_hash, idle_expires_at, absolute_expires_at) \
         values ($1, $2, $3, now() + interval '30 days', now() + interval '90 days')",
    )
    .bind(Uuid::now_v7())
    .bind(user)
    .bind(token_hash(&token))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(SessionToken(token))
}

pub async fn revoke_session(conn: &mut PgConnection, token: &SessionToken) -> Result<(), AppError> {
    sqlx::query("delete from identity.sessions where token_hash = $1")
        .bind(token_hash(&token.0))
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

/// The actor behind a session cookie, or `None` for a guest (unknown,
/// expired, suspended, banned or deleted account). Roles and capabilities
/// are read fresh, so a changed role is visible at once.
pub async fn actor_from_session(
    state: &AppState,
    token: &SessionToken,
) -> Result<Option<Actor>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        user_id: Uuid,
        status: String,
        verified: bool,
        is_owner: bool,
        mfa_at: Option<time::OffsetDateTime>,
    }
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let row: Option<Row> = sqlx::query_as(
        "select u.id as user_id, u.status, \
                (u.email_verified_at is not null) as verified, u.is_owner, s.mfa_at \
         from identity.sessions s \
         join identity.users u on u.id = s.user_id \
         where s.token_hash = $1 \
           and s.idle_expires_at > now() and s.absolute_expires_at > now()",
    )
    .bind(token_hash(&token.0))
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.status != "active" && row.status != "unverified" {
        return Ok(None);
    }
    // last_seen_at at most every 5 minutes (ID-01); also slides the idle end.
    sqlx::query(
        "update identity.sessions \
         set last_seen_at = now(), idle_expires_at = now() + interval '30 days' \
         where token_hash = $1 and last_seen_at < now() - interval '5 minutes'",
    )
    .bind(token_hash(&token.0))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    let user = UserId::from_uuid(row.user_id);
    let roles: Vec<String> = sqlx::query_scalar(
        "select r.key::text from identity.user_roles ur \
         join identity.roles r on r.id = ur.role_id where ur.user_id = $1 order by r.id",
    )
    .bind(row.user_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let capabilities = if row.is_owner {
        Capability::ALL.iter().copied().collect()
    } else {
        super::capabilities(&mut conn, user).await?
    };
    Ok(Some(Actor::User {
        id: user,
        roles: roles.into_iter().map(RoleKey).collect(),
        capabilities,
        verified: row.verified,
        mfa_at: row.mfa_at.map(Timestamp::from_offset),
        is_owner: row.is_owner,
    }))
}

/// `GET /me` body for one user (ID-02), or `None` when there is no such user.
pub async fn me_dto(conn: &mut PgConnection, user: Uuid) -> Result<Option<MeDto>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        handle: String,
        display_name: String,
        bio: String,
        verified: bool,
        is_owner: bool,
        mfa_enabled: bool,
    }
    let row: Option<Row> = sqlx::query_as(
        "select handle::text as handle, display_name, bio, \
                (email_verified_at is not null) as verified, is_owner, \
                (totp_enabled_at is not null) as mfa_enabled \
         from identity.users where id = $1",
    )
    .bind(user)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let roles: Vec<String> = sqlx::query_scalar(
        "select r.key::text from identity.user_roles ur \
         join identity.roles r on r.id = ur.role_id where ur.user_id = $1 order by r.id",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let capabilities: CapabilitySet = if row.is_owner {
        Capability::ALL.iter().copied().collect()
    } else {
        super::capabilities(conn, UserId::from_uuid(user)).await?
    };
    Ok(Some(MeDto {
        id: user,
        handle: row.handle,
        display_name: row.display_name,
        bio: row.bio,
        verified: row.verified,
        roles,
        capabilities: Capability::ALL
            .iter()
            .filter(|cap| capabilities.contains(**cap))
            .map(|cap| cap.as_str().to_owned())
            .collect(),
        mfa_enabled: row.mfa_enabled,
    }))
}

// --- Cookies (ADR-006) -------------------------------------------------------
// On an https origin the `__Host-` names with `Secure`; on a plain-http local
// origin browsers refuse `__Host-` cookies, so the plain names are used and
// `Secure` is left off. That local form must never face the public internet.

fn https(state: &AppState) -> bool {
    state.config.public_origin.scheme() == "https"
}

fn cookie(state: &AppState, name: &str, value: &str, http_only: bool, max_age: i64) -> String {
    let mut out = format!("{name}={value}; Path=/; SameSite=Lax; Max-Age={max_age}");
    if http_only {
        out.push_str("; HttpOnly");
    }
    if https(state) {
        out.push_str("; Secure");
    }
    out
}

const THIRTY_DAYS: i64 = 30 * 24 * 60 * 60;

#[must_use]
pub fn session_cookie(state: &AppState, token: &SessionToken) -> String {
    let name = if https(state) {
        "__Host-vc_session"
    } else {
        "vc_session"
    };
    cookie(state, name, &token.0, true, THIRTY_DAYS)
}

/// Non-secret hint for the frontend: a session exists (ADR-006).
#[must_use]
pub fn logged_in_cookie(state: &AppState) -> String {
    cookie(state, "vc_li", "1", false, THIRTY_DAYS)
}

/// Double-submit CSRF token (PL-02 checks header against this cookie).
/// Readable by scripts on purpose; it is not a credential.
#[must_use]
pub fn csrf_cookie(state: &AppState) -> String {
    let name = if https(state) {
        "__Host-vc_csrf"
    } else {
        "vc_csrf"
    };
    cookie(state, name, &random_token(), false, THIRTY_DAYS)
}

/// Logout removes both cookies (ID-01), under either name.
#[must_use]
pub fn cleared_cookies(state: &AppState) -> Vec<String> {
    ["__Host-vc_session", "vc_session", "vc_li"]
        .iter()
        .map(|name| cookie(state, name, "", *name != "vc_li", 0))
        .collect()
}

fn cookie_value<'a>(headers: &'a HeaderMap, names: &[&str]) -> Option<&'a str> {
    headers
        .get_all(axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, value)| names.contains(name) && !value.is_empty())
        .map(|(_, value)| value)
}

/// The session token of a request. The plain name is accepted only on a
/// plain-http origin; https accepts only `__Host-vc_session`.
#[must_use]
pub fn session_token(state: &AppState, headers: &HeaderMap) -> Option<SessionToken> {
    let name = if https(state) {
        "__Host-vc_session"
    } else {
        "vc_session"
    };
    cookie_value(headers, &[name]).map(|value| SessionToken(value.to_owned()))
}
