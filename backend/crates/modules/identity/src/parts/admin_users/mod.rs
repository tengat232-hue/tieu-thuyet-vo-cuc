//! `admin_users` part: finding accounts, giving roles (ID-03).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::str::FromStr;

use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use governance::api::{AuditEntry, record};
use kernel::text::clean_line;
use kernel::{Actor, AppError, Capability, Cursor, Timestamp, UserId};
use platform::access::{Cap, FreshMfa, SessionActor};
use platform::http::{ClientIp, error_response};
use platform::{AppState, ModuleDef};
use serde_json::json;
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use super::mfa::events::report;
use crate::api::dto::{AdminUserDto, AdminUserItemDto, AdminUserPageDto, PutRolesRequest};
use crate::api::{SystemRole, db_err, forget_user};
use crate::id01::network;

/// So many accounts are on one page.
const PAGE: usize = 50;

fn invalid(code: &'static str, field: &str, why: &'static str) -> AppError {
    AppError::invalid(code, BTreeMap::from([(field.to_owned(), why)]))
}

fn unknown() -> AppError {
    AppError::not_found("auth.user_not_found")
}

/// `b***@example.com`
fn masked(email: &str) -> String {
    let first = email.chars().next().unwrap_or('*');
    let host = email.rsplit('@').next().unwrap_or_default();
    format!("{first}***@{host}")
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    handle: String,
    display_name: String,
    status: String,
    roles: Vec<String>,
}

/// By the complete address, or by the start of the handle.
async fn search(state: &AppState, query: &HashMap<String, String>) -> Result<Vec<Row>, AppError> {
    let q = query.get("q").map(|q| q.trim().to_lowercase());
    let q = q.filter(|q| q.chars().count() >= 3);
    let q = q.ok_or_else(|| invalid("auth.search_invalid", "q", "at least 3 characters"))?;
    let after: String = match query.get("cursor") {
        Some(cursor) => Cursor::from_raw(cursor).decode()?,
        None => String::new(),
    };
    let (condition, value) = if q.contains('@') {
        ("lower(u.email::text) like $1", format!("{q}%"))
    } else {
        let plain = q
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        ("lower(u.handle::text) like $1", format!("{plain}%"))
    };
    let sql = format!(
        "select u.id, u.handle::text as handle, u.display_name, u.status,
             array(select r.key::text from identity.user_roles ur
                 join identity.roles r on r.id = ur.role_id
                 where ur.user_id = u.id order by 1) as roles
         from identity.users u
         where {condition} and lower(u.handle::text) collate \"C\" > $2
         order by lower(u.handle::text) collate \"C\" limit 51"
    );
    let mut conn = state.db.acquire().await?;
    sqlx::query_as(&sql)
        .bind(value)
        .bind(after)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)
}

fn page(mut rows: Vec<Row>) -> AdminUserPageDto {
    let more = rows.get(PAGE).is_some();
    rows.truncate(PAGE);
    let last = rows.last().filter(|_| more);
    let next_cursor = last.map(|row| Cursor::encode(&row.handle).as_str().to_owned());
    let items = rows
        .into_iter()
        .map(|row| AdminUserItemDto {
            id: row.id,
            handle: row.handle,
            display_name: row.display_name,
            status: row.status,
            roles: row.roles,
        })
        .collect();
    AdminUserPageDto { items, next_cursor }
}

async fn roles_of(conn: &mut PgConnection, user: UserId) -> Result<BTreeSet<String>, AppError> {
    let roles: Vec<String> = sqlx::query_scalar(
        "select r.key::text from identity.user_roles u
         join identity.roles r on r.id = u.role_id where u.user_id = $1",
    )
    .bind(user.as_uuid())
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    Ok(roles.into_iter().collect())
}

#[derive(sqlx::FromRow)]
struct Details {
    handle: String,
    display_name: String,
    email: Option<String>,
    verified: bool,
    status: String,
    suspended_until: Option<OffsetDateTime>,
    mfa_enabled: bool,
    created_at: OffsetDateTime,
}

async fn details(state: &AppState, actor: &Actor, id: &str) -> Result<AdminUserDto, AppError> {
    let user = UserId::from_uuid(Uuid::parse_str(id).map_err(|_| unknown())?);
    let mut conn = state.db.acquire().await?;
    let row: Details = sqlx::query_as(
        "select handle::text, display_name, email::text, status, suspended_until, created_at,
             email_verified_at is not null as verified,
             totp_enabled_at is not null as mfa_enabled
         from identity.users where id = $1",
    )
    .bind(user.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?
    .ok_or_else(unknown)?;
    let whole = actor.can(Capability::UserRolesAssign);
    let shown = |email: String| if whole { email } else { masked(&email) };
    Ok(AdminUserDto {
        id: user.as_uuid(),
        handle: row.handle,
        display_name: row.display_name,
        email: row.email.map(shown),
        verified: row.verified,
        status: row.status,
        suspended_until: row.suspended_until.map(Timestamp::from_offset),
        roles: roles_of(&mut conn, user).await?.into_iter().collect(),
        mfa_enabled: row.mfa_enabled,
        created_at: Timestamp::from_offset(row.created_at),
    })
}

/// The whole list of roles, if it is one that somebody may have.
fn checked(roles: Vec<String>) -> Result<BTreeSet<String>, AppError> {
    let wrong = |why| Err(invalid("auth.roles_invalid", "roles", why));
    let roles: BTreeSet<String> = roles.into_iter().collect();
    if roles.is_empty() {
        return wrong("at least one role");
    }
    if roles.iter().any(|role| SystemRole::from_str(role).is_err()) {
        return wrong("an unknown role");
    }
    let bundle = roles.iter().any(|role| role.starts_with("staff-"));
    if bundle && !roles.contains("staff") {
        return wrong("staff rights without the role staff");
    }
    Ok(roles)
}

async fn set_roles(
    state: &AppState,
    actor: &SessionActor,
    prefix: String,
    id: &str,
    body: PutRolesRequest,
) -> Result<(), AppError> {
    let user = UserId::from_uuid(Uuid::parse_str(id).map_err(|_| unknown())?);
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let protected: Option<bool> =
        sqlx::query_scalar("select is_owner from identity.users where id = $1 for update")
            .bind(user.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
    if protected.ok_or_else(unknown)? {
        return Err(AppError::forbidden("auth.owner_protected"));
    }
    if actor.id == user {
        return Err(AppError::forbidden("auth.forbidden"));
    }
    let after = checked(body.roles)?;
    let before = roles_of(&mut tx, user).await?;
    let admin = |roles: &BTreeSet<String>| roles.contains("admin");
    let owner = matches!(&actor.ctx.actor, Actor::User { is_owner: true, .. });
    if admin(&before) && !admin(&after) && !owner {
        return Err(AppError::forbidden("auth.forbidden"));
    }
    let reason = clean_line(&body.reason, 3..=300)
        .map_err(|_| invalid("auth.reason_invalid", "reason", "3 to 300 characters"))?;
    sqlx::query("delete from identity.user_roles where user_id = $1")
        .bind(user.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let names: Vec<String> = after.iter().cloned().collect();
    sqlx::query(
        "insert into identity.user_roles (user_id, role_id, granted_by, granted_at)
         select $1, id, $2, $3 from identity.roles where key::text = any($4)",
    )
    .bind(user.as_uuid())
    .bind(actor.id.as_uuid())
    .bind(actor.ctx.now.as_offset())
    .bind(&names)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    if admin(&after) && !admin(&before) {
        let (now, request) = (actor.ctx.now, &actor.ctx.request_id);
        report(&mut tx, user, "admin_added", now, request).await?;
    }
    let entry = AuditEntry {
        ctx: actor.ctx.clone(),
        action: "admin.roles",
        target_type: "user",
        target_id: user.to_string(),
        before: Some(json!({ "roles": before })),
        after: Some(json!({ "roles": after })),
        reason: Some(reason),
        ip_prefix: Some(prefix),
    };
    record(&mut tx, entry).await?;
    tx.commit().await.map_err(db_err)?;
    forget_user(user);
    Ok(())
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users",
    params(("q" = Option<String>, Query, description = "Search"), ("cursor" = Option<String>, Query, description = "Cursor")),
    responses((status = 200, description = "Declared, not built", body = AdminUserPageDto))
)]
pub async fn list_users(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::UserView as u8 }>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match search(&state, &query).await {
        Ok(rows) => Json(page(rows)).into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{id}",
    params(("id" = String, Path, description = "User id")),
    responses((status = 200, description = "Declared, not built", body = AdminUserDto))
)]
pub async fn get_user(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::UserView as u8 }>,
    Path(id): Path<String>,
) -> Response {
    match details(&state, &actor.ctx.actor, &id).await {
        Ok(answer) => Json(answer).into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{id}/roles",
    params(("id" = String, Path, description = "User id")),
    request_body = PutRolesRequest,
    responses((status = 204, description = "Declared, not built"))
)]
pub async fn put_roles(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::UserRolesAssign as u8 }>,
    _: FreshMfa,
    Extension(ip): Extension<ClientIp>,
    Path(id): Path<String>,
    Json(body): Json<PutRolesRequest>,
) -> Response {
    match set_roles(&state, &actor, network(ip.0, 24, 48), &id, body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_users, get_user, put_roles),
    components(schemas(AdminUserDto, AdminUserItemDto, AdminUserPageDto, PutRolesRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/users", get(list_users))
        .route("/admin/users/{id}", get(get_user))
        .route("/admin/users/{id}/roles", put(put_roles))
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
        error_codes: &[
            "auth.search_invalid",
            "auth.roles_invalid",
            "auth.reason_invalid",
        ],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    /// The routes of this part in the document.
    #[test]
    fn declares_its_routes() {
        let document = serde_json::to_value(super::openapi()).unwrap();
        let mut declared = Vec::new();
        for (path, item) in document["paths"].as_object().unwrap() {
            for method in item.as_object().unwrap().keys() {
                declared.push((path.as_str(), method.as_str()));
            }
        }
        declared.sort_unstable();
        let mut expected = [
            ("/api/v1/admin/users", "get"),
            ("/api/v1/admin/users/{id}", "get"),
            ("/api/v1/admin/users/{id}/roles", "put"),
        ];
        expected.sort_unstable();
        assert_eq!(declared, expected);
    }
}
