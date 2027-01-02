//! `bootstrap` part (ID-01): the first admin, created on the command
//! line, and the way back for a lost phone. No web route can do either.

use std::collections::BTreeMap;

use axum::Router;
use governance::api::{AuditEntry, record};
use kernel::{Actor, AppError, Ctx, RequestId, UserId};
use platform::{AppState, ModuleDef};
use sqlx::Acquire as _;
use uuid::Uuid;

use crate::api::normalize_email;
use crate::parts::password::{hash, policy};
use crate::parts::sessions::forget_user;

fn db_error() -> AppError {
    AppError::internal(anyhow::anyhow!("the database refused the command"))
}

fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    let labels: Vec<&str> = domain.split('.').collect();
    !local.is_empty()
        && !email.contains(char::is_whitespace)
        && labels.len() >= 2
        && labels
            .iter()
            .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
}

fn ctx(state: &AppState, command: &str) -> Ctx {
    Ctx {
        actor: Actor::Guest { device: None },
        request_id: RequestId(command.to_owned()),
        now: state.clock.now(),
    }
}

/// Creates the owner: `active`, confirmed, the role `admin`, `is_owner`.
/// Fails, changing nothing, when an owner exists, the address is in use
/// or invalid, or the password is weak. Two calls at once: one wins.
pub(crate) async fn bootstrap_owner(
    state: &AppState,
    email: &str,
    password: &str,
) -> Result<(), AppError> {
    let email = email.trim();
    if !valid_email(email) {
        return Err(AppError::invalid(
            "auth.email_invalid",
            BTreeMap::from([("email".to_owned(), "invalid")]),
        ));
    }
    let stored = hash(policy(password)?).await?;
    let now = state.clock.now().as_offset();
    let user = UserId::new();
    let handle = format!("owner_{}", &user.as_uuid().simple().to_string()[..8]);
    let display_name = email.split('@').next().unwrap_or_default();
    let mut conn = state.db.acquire().await.map_err(|_| db_error())?;
    let mut tx = conn.begin().await.map_err(|_| db_error())?;
    sqlx::query("select pg_advisory_xact_lock(120001)")
        .execute(&mut *tx)
        .await
        .map_err(|_| db_error())?;
    let taken: bool = sqlx::query_scalar(
        "select exists (select 1 from identity.users where is_owner)
             or exists (select 1 from identity.users
                        where lower(email::text) = $1)",
    )
    .bind(normalize_email(email))
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    if taken {
        return Err(AppError::conflict("auth.owner_protected"));
    }
    sqlx::query(
        "insert into identity.users
         (id, handle, email, email_verified_at, display_name, status, is_owner,
          created_at, updated_at)
         values ($1, $2, $3, $4, $5, 'active', true, $4, $4)",
    )
    .bind(user.as_uuid())
    .bind(handle)
    .bind(email)
    .bind(now)
    .bind(display_name)
    .execute(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    sqlx::query(
        "insert into identity.credentials (user_id, password_hash, password_changed_at)
         values ($1, $2, $3)",
    )
    .bind(user.as_uuid())
    .bind(stored)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    sqlx::query(
        "insert into identity.user_roles (user_id, role_id)
         select $1, id from identity.roles where key::text = 'admin'",
    )
    .bind(user.as_uuid())
    .execute(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    record(
        &mut tx,
        AuditEntry {
            ctx: ctx(state, "admin-bootstrap"),
            action: "admin.bootstrap",
            target_type: "user",
            target_id: user.as_uuid().to_string(),
            before: None,
            after: None,
            reason: None,
            ip_prefix: None,
        },
    )
    .await?;
    tx.commit().await.map_err(|_| db_error())
}

/// The way back for a lost phone: the secret and the lock go, all
/// sessions end, an audit row and a `security_events` row stay.
pub(crate) async fn reset_2fa(state: &AppState, email: &str) -> Result<(), AppError> {
    let now = state.clock.now().as_offset();
    let mut conn = state.db.acquire().await.map_err(|_| db_error())?;
    let mut tx = conn.begin().await.map_err(|_| db_error())?;
    let user: Option<Uuid> = sqlx::query_scalar(
        "select id from identity.users where lower(email::text) = $1 for update",
    )
    .bind(normalize_email(email))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    let Some(user) = user else {
        return Err(AppError::not_found("auth.user_not_found"));
    };
    sqlx::query(
        "update identity.users
         set totp_secret_enc = null, totp_enabled_at = null, mfa_key_id = null,
             mfa_failures = 0, mfa_locked_at = null, updated_at = $2
         where id = $1",
    )
    .bind(user)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    sqlx::query("delete from identity.sessions where user_id = $1")
        .bind(user)
        .execute(&mut *tx)
        .await
        .map_err(|_| db_error())?;
    sqlx::query(
        "insert into identity.security_events (at, user_id, kind, request_id)
         values ($1, $2, 'mfa_reset', 'admin-reset-2fa')",
    )
    .bind(now)
    .bind(user)
    .execute(&mut *tx)
    .await
    .map_err(|_| db_error())?;
    record(
        &mut tx,
        AuditEntry {
            ctx: ctx(state, "admin-reset-2fa"),
            action: "admin.reset_2fa",
            target_type: "user",
            target_id: user.to_string(),
            before: None,
            after: None,
            reason: None,
            ip_prefix: None,
        },
    )
    .await?;
    tx.commit().await.map_err(|_| db_error())?;
    forget_user(UserId::from_uuid(user));
    Ok(())
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::routing::get;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::HashMap;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// This part declares no route yet: it must keep the routes already
    /// registered and declare none in `OpenAPI`. A later module replaces
    /// only its own lines here.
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
        let app = routes(Router::new().route("/probe", get(|| async { StatusCode::OK })))
            .with_state(state);
        let request = Request::builder()
            .uri("/probe")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
        let document = serde_json::to_value(openapi()).unwrap();
        assert!(
            document["paths"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
    }
}
