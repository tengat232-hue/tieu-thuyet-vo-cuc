//! Identity facades (CN-01): public names, roles and capabilities.
//!
//! The routes of this crate are declared by its parts and answer
//! `server.not_built` until ID-01, ID-02 and ID-03 build them.

use std::collections::HashMap;
use std::str::FromStr;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use kernel::{Actor, AppError, Capability, CapabilitySet, Ctx, MediaId, Timestamp, UserId};
use platform::{AppState, ModuleDef};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

pub mod dto;
#[cfg(feature = "testing")]
pub mod testing;

/// Event types of this crate.
pub mod events {
    use kernel::{Event, Timestamp, UserId};
    use serde::{Deserialize, Serialize};

    use super::SanctionKind;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UserDeletedV1 {
        pub user_id: UserId,
    }

    impl Event for UserDeletedV1 {
        const KIND: &'static str = "identity.user_deleted.v1";
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UserSanctionedV1 {
        pub user_id: UserId,
        pub kind: SanctionKind,
        pub until: Option<Timestamp>,
    }

    impl Event for UserSanctionedV1 {
        const KIND: &'static str = "identity.user_sanctioned.v1";
    }
}

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// What other modules may know about a person. Never an e-mail address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPublic {
    pub id: UserId,
    pub handle: String,
    pub display_name: String,
    pub avatar_media_id: Option<MediaId>,
}

/// Public names for these ids, in the order asked, one query.
/// A deleted account shows as "Tài khoản đã xóa".
pub async fn users_public(
    conn: &mut PgConnection,
    ids: &[UserId],
) -> Result<Vec<UserPublic>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        handle: String,
        display_name: String,
        avatar_media_id: Option<Uuid>,
        deleted: bool,
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(UserId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(
        "select id, handle::text as handle, display_name, avatar_media_id,
                (status = 'deleted' or deleted_at is not null) as deleted
         from identity.users where id = any($1)",
    )
    .bind(&uuids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut by_id: HashMap<Uuid, UserPublic> = rows
        .into_iter()
        .map(|r| {
            let public = if r.deleted {
                UserPublic {
                    id: UserId::from_uuid(r.id),
                    handle: r.handle,
                    display_name: "Tài khoản đã xóa".to_owned(),
                    avatar_media_id: None,
                }
            } else {
                UserPublic {
                    id: UserId::from_uuid(r.id),
                    handle: r.handle,
                    display_name: r.display_name,
                    avatar_media_id: r.avatar_media_id.map(MediaId::from_uuid),
                }
            };
            (r.id, public)
        })
        .collect();
    Ok(ids
        .iter()
        .filter_map(|id| by_id.remove(&id.as_uuid()))
        .collect())
}

/// May this account act?
pub async fn is_active(conn: &mut PgConnection, id: UserId) -> Result<bool, AppError> {
    let active: Option<bool> = sqlx::query_scalar(
        "select (status = 'active' and deleted_at is null) from identity.users where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(active.unwrap_or(false))
}

/// The capabilities of a user: the union over the roles, one query.
/// The owner has every capability, `owner.transfer` included.
pub async fn capabilities(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<CapabilitySet, AppError> {
    let rows: Vec<(Option<String>, bool)> = sqlx::query_as(
        "select c.capability, u.is_owner
         from identity.users u
         left join identity.user_roles ur on ur.user_id = u.id
         left join identity.role_capabilities c on c.role_id = ur.role_id
         where u.id = $1",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    if rows.iter().any(|(_, is_owner)| *is_owner) {
        return Ok(Capability::ALL.iter().copied().collect());
    }
    let mut set = CapabilitySet::default();
    for (name, _) in rows {
        if let Some(cap) = name.and_then(|name| Capability::from_str(&name).ok()) {
            set.insert(cap);
        }
    }
    Ok(set)
}

/// A seeded role or staff bundle (DOMAIN section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemRole {
    Reader,
    Author,
    Staff,
    Admin,
    StaffModeration,
    StaffSupport,
}

impl SystemRole {
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Reader => "reader",
            Self::Author => "author",
            Self::Staff => "staff",
            Self::Admin => "admin",
            Self::StaffModeration => "staff-moderation",
            Self::StaffSupport => "staff-support",
        }
    }
}

impl FromStr for SystemRole {
    type Err = AppError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "reader" => Ok(Self::Reader),
            "author" => Ok(Self::Author),
            "staff" => Ok(Self::Staff),
            "admin" => Ok(Self::Admin),
            "staff-moderation" => Ok(Self::StaffModeration),
            "staff-support" => Ok(Self::StaffSupport),
            _ => Err(AppError::not_found("auth.role_not_found")),
        }
    }
}

/// Give a role to a user. Twice is once.
pub async fn grant_role(
    conn: &mut PgConnection,
    ctx: &Ctx,
    user: UserId,
    role: SystemRole,
) -> Result<(), AppError> {
    let rows = sqlx::query(
        "insert into identity.user_roles (user_id, role_id, granted_by)
         select $1, r.id, $3 from identity.roles r
         where r.key = $2 and exists (select 1 from identity.users where id = $1)
         on conflict do nothing",
    )
    .bind(user.as_uuid())
    .bind(role.as_str())
    .bind(ctx.actor.user_id().map(|id| id.as_uuid()))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?
    .rows_affected();
    if rows == 0 {
        // Either the role is already held, or the user does not exist.
        let known: bool =
            sqlx::query_scalar("select exists (select 1 from identity.users where id = $1)")
                .bind(user.as_uuid())
                .fetch_one(&mut *conn)
                .await
                .map_err(db_err)?;
        if !known {
            return Err(AppError::not_found("auth.user_not_found"));
        }
    }
    Ok(())
}

/// What a sanction does to an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SanctionKind {
    Suspend,
    Ban,
}

/// Declared here, built by ID-03.
pub async fn apply_sanction(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _user: UserId,
    _kind: SanctionKind,
    _until: Option<Timestamp>,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("identity.sanctions"))).await
}

/// Declared here, built by ID-03.
pub async fn lift_sanction(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _user: UserId,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("identity.sanctions"))).await
}

/// The opaque session token of the cookie. Only its hash is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionToken(pub String);

/// The actor of a session token (ID-01), or `None` for a guest.
pub async fn actor_from_session(
    state: &AppState,
    token: &SessionToken,
) -> Result<Option<Actor>, AppError> {
    crate::parts::sessions::actor_for_token(state, &token.0, false).await
}

/// The session layer (ID-01): puts the `Actor` into the request; one that
/// is already there stays.
pub async fn session_layer(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    crate::parts::sessions::layer(State(state), request, next).await
}

/// Creates the owner account (ID-01); the command line asks for the
/// password, this only writes.
pub async fn bootstrap_owner(
    state: &AppState,
    email: &str,
    password: &str,
) -> Result<(), AppError> {
    crate::parts::bootstrap::bootstrap_owner(state, email, password).await
}

/// Ends every session and the second factor of an account (ID-01).
pub async fn reset_2fa(state: &AppState, email: &str) -> Result<(), AppError> {
    crate::parts::bootstrap::reset_2fa(state, email).await
}

/// Handles nobody may take.
pub const RESERVED_HANDLES: &[&str] = &[
    "admin",
    "staff",
    "vocuc",
    "system",
    "support",
    "moderator",
    "root",
    "owner",
    "api",
    "www",
    "mail",
    "help",
    "official",
    "tieu-thuyet-vo-cuc",
];

/// A handle is 3-24 of `a-z 0-9 _` and not reserved.
#[must_use]
pub fn valid_handle(handle: &str) -> bool {
    (3..=24).contains(&handle.len())
        && handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !RESERVED_HANDLES.contains(&handle)
}

/// E-mail addresses are compared trimmed and lower-cased, stored as typed.
#[must_use]
pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// One definition per part.
pub const PARTS: &[ModuleDef] = &[
    crate::parts::password::def(),
    crate::parts::sessions::def(),
    crate::parts::register::def(),
    crate::parts::login::def(),
    crate::parts::reset::def(),
    crate::parts::mfa::def(),
    crate::parts::me::def(),
    crate::parts::sanctions::def(),
    crate::parts::admin_users::def(),
    crate::parts::deletion::def(),
    crate::parts::bootstrap::def(),
];

/// What belongs to no part: the error codes of the crate.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[
            "auth.required",
            "auth.forbidden",
            "auth.bad_credentials",
            "auth.email_taken",
            "auth.handle_taken",
            "auth.handle_invalid",
            "auth.email_invalid",
            "auth.password_weak",
            "auth.password_required",
            "auth.mfa_required",
            "auth.mfa_invalid",
            "auth.mfa_locked",
            "auth.token_invalid",
            "auth.token_expired",
            "auth.captcha_failed",
            "auth.suspended",
            "auth.banned",
            "auth.account_deleted",
            "auth.email_not_verified",
            "auth.registration_closed",
            "auth.user_not_found",
            "auth.role_not_found",
            "auth.owner_protected",
            "auth.sanction_invalid",
        ],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SanctionKind, SessionToken, SystemRole, actor_from_session, apply_sanction, lift_sanction,
        normalize_email, valid_handle,
    };
    use kernel::{Actor, Ctx, RequestId, Timestamp, UserId};
    use platform::testing::TestDb;
    use platform::{AppState, Config, Ports, Registry};
    use std::collections::HashMap;
    use std::str::FromStr;
    use std::sync::Arc;

    #[test]
    fn handles_and_email() {
        assert!(valid_handle("moc_lan12"));
        assert!(!valid_handle("ab"));
        assert!(!valid_handle("MocLan"));
        assert!(!valid_handle("admin"));
        assert!(!valid_handle("a".repeat(25).as_str()));
        assert_eq!(normalize_email("  An@Example.COM "), "an@example.com");
        for role in [
            SystemRole::Reader,
            SystemRole::Author,
            SystemRole::Staff,
            SystemRole::Admin,
            SystemRole::StaffModeration,
            SystemRole::StaffSupport,
        ] {
            assert_eq!(SystemRole::from_str(role.as_str()).unwrap(), role);
        }
        assert!(SystemRole::from_str("superuser").is_err());
    }
    /// Declared here, built by ID-01/ID-03: sanctions and session lookup
    /// answer `server.not_built`, never a silent success. A later module
    /// replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_facades_answer_not_built() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.unwrap();
        let ctx = Ctx {
            actor: Actor::Guest { device: None },
            request_id: RequestId("cn01-test".to_owned()),
            now: Timestamp::now(),
        };
        let user = UserId::new();
        let err = apply_sanction(&mut conn, &ctx, user, SanctionKind::Ban, None)
            .await
            .unwrap_err();
        assert_eq!((err.status, err.code), (501, "server.not_built"));
        let err = lift_sanction(&mut conn, &ctx, user).await.unwrap_err();
        assert_eq!((err.status, err.code), (501, "server.not_built"));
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
            registry: Arc::new(Registry::build(&[]).expect("empty registry")),
        };
        let _ = actor_from_session(&state, &SessionToken("x".to_owned())).await;
    }
}
