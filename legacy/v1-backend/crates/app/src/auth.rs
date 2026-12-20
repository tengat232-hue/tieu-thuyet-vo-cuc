//! Auth use-cases: register, login, refresh rotation, logout.
//!
//! Anti-enumeration: login failures return the same message whether the
//! email is unknown or the password is wrong.

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rand_core::OsRng;
use std::sync::Arc;
use ttvc_common::AppConfig;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

use crate::tokens::{hash_token, issue_access_token, issue_refresh_token, RefreshTokenPair};

/// Uniform login failure — never reveal whether the email exists.
fn bad_credentials() -> AppError {
    AppError::Unauthorized
}

fn hash_password(password: &Password) -> Result<String, AppError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.expose_secret().as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(AppError::internal)
}

fn verify_password(password: &Password, hash: &str) -> Result<(), AppError> {
    let parsed = PasswordHash::new(hash).map_err(|_| bad_credentials())?;
    Argon2::default()
        .verify_password(password.expose_secret().as_bytes(), &parsed)
        .map_err(|_| bad_credentials())
}

pub struct RegisterInput {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

/// Register a new user. The very first user becomes admin (bootstrap guard:
/// the system always keeps at least one admin).
pub async fn register(
    db: &Arc<dyn DbAdapter>,
    input: RegisterInput,
) -> Result<(User, bool), AppError> {
    let email = Email::parse(&input.email)?;
    let password = Password::parse(&input.password)?;
    let display_name = DisplayName::parse(&input.display_name)?;
    let password_hash = hash_password(&password)?;

    let is_first = db.count_users().await? == 0;
    let role = if is_first { Role::Admin } else { Role::Reader };
    let user = db
        .create_user(email.as_str(), &password_hash, display_name.as_str(), role)
        .await?;
    if is_first {
        tracing::info!(
            event = "auth.first_admin",
            user_id = %user.id,
            "first registered user promoted to admin"
        );
    }
    Ok((user, is_first))
}

pub struct LoginOutput {
    pub user: User,
    pub access_token: String,
    pub refresh: RefreshTokenPair,
}

/// Authenticate. Returns identical errors for unknown email vs wrong password.
pub async fn login(
    db: &Arc<dyn DbAdapter>,
    config: &AppConfig,
    email: &str,
    password: &str,
) -> Result<LoginOutput, AppError> {
    let email = Email::parse(email)?;
    let password = Password::parse(password).map_err(|_| bad_credentials())?;
    let user = db
        .find_user_by_email(email.as_str())
        .await?
        .ok_or_else(bad_credentials)?;
    if user.is_banned() {
        return Err(AppError::Forbidden);
    }
    verify_password(&password, &user.password_hash)?;

    let access_token = issue_access_token(&user, config)?;
    let refresh = issue_refresh_token(config);
    db.store_refresh_token(user.id, &refresh.hash, refresh.expires_at)
        .await?;
    tracing::info!(event = "auth.login", user_id = %user.id, "login success");
    Ok(LoginOutput { user, access_token, refresh })
}

pub struct RefreshOutput {
    pub user: User,
    pub access_token: String,
    pub refresh: RefreshTokenPair,
}

/// Rotate a refresh token: the old one is revoked, a new pair is issued.
pub async fn refresh(
    db: &Arc<dyn DbAdapter>,
    config: &AppConfig,
    refresh_plain: &str,
) -> Result<RefreshOutput, AppError> {
    let hash = hash_token(refresh_plain);
    let user = db
        .find_refresh_token_user(&hash)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.is_banned() {
        return Err(AppError::Forbidden);
    }
    db.revoke_refresh_token(&hash).await?;
    let access_token = issue_access_token(&user, config)?;
    let refresh = issue_refresh_token(config);
    db.store_refresh_token(user.id, &refresh.hash, refresh.expires_at)
        .await?;
    Ok(RefreshOutput { user, access_token, refresh })
}

/// Revoke a refresh token. Idempotent — unknown tokens are still "logged out".
pub async fn logout(db: &Arc<dyn DbAdapter>, refresh_plain: &str) -> Result<(), AppError> {
    let hash = hash_token(refresh_plain);
    db.revoke_refresh_token(&hash).await?;
    Ok(())
}
