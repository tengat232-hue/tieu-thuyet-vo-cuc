//! Thin doors to the functions of ID-01 for its acceptance tests, behind
//! the feature `testing`, never in the binary. No logic of their own.

use std::net::IpAddr;

use kernel::{AppError, UserId};
use platform::AppState;
use sqlx::PgConnection;

use super::SessionToken;
use crate::parts::{password, sessions};

pub async fn set_password(
    conn: &mut PgConnection,
    user: UserId,
    password: &str,
) -> Result<(), AppError> {
    password::set_password(conn, user, password).await
}

/// The device-cookie value for a browser after a reset.
pub async fn device_cookie(state: &AppState, user: UserId) -> Result<String, AppError> {
    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|_| sessions::not_ready())?;
    let version: Option<i32> =
        sqlx::query_scalar("select password_version from identity.users where id = $1")
            .bind(user.as_uuid())
            .fetch_optional(&mut *conn)
            .await
            .map_err(|_| sessions::not_ready())?;
    let version = version.ok_or_else(|| AppError::not_found("auth.user_not_found"))?;
    sessions::device_cookie(state, user, version).ok_or_else(sessions::not_ready)
}

pub fn ticket_user(state: &AppState, ticket: &str, ip: IpAddr) -> Option<UserId> {
    sessions::ticket_user(state, ticket, ip)
}

pub async fn revoke(state: &AppState, token: &SessionToken) -> Result<(), AppError> {
    sessions::revoke(state, token).await
}

pub async fn revoke_all(
    state: &AppState,
    user: UserId,
    except: Option<&SessionToken>,
) -> Result<(), AppError> {
    sessions::revoke_all(state, user, except).await
}

/// After the commit of a change of roles or state.
pub fn forget_user(user: UserId) {
    sessions::forget_user(user);
}
