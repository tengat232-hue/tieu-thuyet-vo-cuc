//! JWT access/refresh tokens.
//!
//! Security: algorithm is pinned to HS256 on both encode and decode —
//! `none` (or any other algorithm) is always rejected.

use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ttvc_common::AppConfig;
use ttvc_domain::{AppError, Role, User, UserId};
use uuid::Uuid;

/// JWT claims. `typ` distinguishes access from refresh tokens.
#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    sub: String,
    role: String,
    typ: String,
    exp: usize,
    iat: usize,
}

/// Issue a short-lived access token for `user`.
pub fn issue_access_token(user: &User, config: &AppConfig) -> Result<String, AppError> {
    let now = Utc::now();
    let claims = Claims {
        sub: user.id.to_string(),
        role: user.role.as_str().to_string(),
        typ: "access".to_string(),
        iat: now.timestamp() as usize,
        exp: (now + Duration::minutes(config.jwt_access_ttl_minutes)).timestamp() as usize,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(config.jwt_access_secret.as_bytes()),
    )
    .map_err(AppError::internal)
}

/// Decode + validate an access token. Rejects wrong algorithm and wrong `typ`.
pub fn decode_access_token(token: &str, config: &AppConfig) -> Result<(UserId, Role), AppError> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(config.jwt_access_secret.as_bytes()),
        &validation,
    )
    .map_err(|_| AppError::Unauthorized)?;
    if data.claims.typ != "access" {
        return Err(AppError::Unauthorized);
    }
    let user_id = Uuid::parse_str(&data.claims.sub).map_err(|_| AppError::Unauthorized)?;
    let role = Role::parse(&data.claims.role).map_err(|_| AppError::Unauthorized)?;
    Ok((UserId(user_id), role))
}

/// A refresh token: random secret returned to the client; only the SHA-256
/// hash is stored server-side.
pub struct RefreshTokenPair {
    pub plain: String,
    pub hash: String,
    pub expires_at: chrono::DateTime<Utc>,
}

pub fn issue_refresh_token(config: &AppConfig) -> RefreshTokenPair {
    let plain = Uuid::new_v4().to_string() + &Uuid::new_v4().to_string();
    let hash = hash_token(&plain);
    let expires_at = Utc::now() + Duration::days(config.jwt_refresh_ttl_days);
    RefreshTokenPair { plain, hash, expires_at }
}

/// SHA-256 hex of a token, for storage/comparison. Never store the plain token.
pub fn hash_token(plain: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(plain.as_bytes());
    format!("{:x}", hasher.finalize())
}
