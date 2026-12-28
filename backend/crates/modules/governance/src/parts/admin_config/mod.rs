//! `admin_config` part: settings and flags (ID-03).

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use kernel::text::clean_line;
use kernel::{AppError, Capability, Ctx, Timestamp};
use platform::access::{Cap, FreshMfa};
use platform::http::{ClientIp, error_response};
use platform::{AppState, ModuleDef};
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection};
use time::OffsetDateTime;

use crate::api::dto::{FlagDto, PutFlagRequest, PutSettingRequest, SettingDto};
use crate::api::{
    AuditEntry, Flag, SettingKey, cache_forget, db_err, record, set_flag, set_setting,
};
use crate::parts::prefix;

fn reason(text: &str) -> Result<String, AppError> {
    clean_line(text, 3..=300).map_err(|_| {
        let fields = BTreeMap::from([("reason".to_owned(), "3 to 300 characters")]);
        AppError::invalid("governance.bad_reason", fields)
    })
}

/// What changed, by whom, and why.
struct Change {
    action: &'static str,
    target: &'static str,
    key: &'static str,
    before: Value,
    after: Value,
    reason: String,
}

async fn audit(
    conn: &mut PgConnection,
    ctx: Ctx,
    ip: ClientIp,
    change: Change,
) -> Result<(), AppError> {
    let entry = AuditEntry {
        ctx,
        action: change.action,
        target_type: change.target,
        target_id: change.key.to_owned(),
        before: Some(change.before),
        after: Some(change.after),
        reason: Some(change.reason),
        ip_prefix: Some(prefix(ip.0)),
    };
    record(conn, entry.clone()).await?;
    record(conn, entry).await
}

async fn settings(state: &AppState) -> Result<Vec<SettingDto>, AppError> {
    let mut conn = state.db.acquire().await?;
    let rows: Vec<(String, Value, OffsetDateTime)> =
        sqlx::query_as("select key, value, updated_at from governance.settings")
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
    let mut rows: HashMap<String, (Value, OffsetDateTime)> = rows
        .into_iter()
        .map(|(key, value, at)| (key, (value, at)))
        .collect();
    let list = SettingKey::ALL.iter().map(|key| {
        let default = key.default_value();
        let stored = rows.remove(key.as_str());
        let (value, at) = stored.unwrap_or((default.clone(), OffsetDateTime::UNIX_EPOCH));
        let value = if key.accepts(&value) {
            value
        } else {
            tracing::warn!(setting = key.as_str(), "stored setting does not fit");
            default.clone()
        };
        let (min, max) = key.limits();
        SettingDto {
            key: key.as_str().to_owned(),
            value,
            default,
            min,
            max,
            updated_at: Timestamp::from_offset(at),
        }
    });
    Ok(list.collect())
}

async fn change_setting(
    state: &AppState,
    ctx: Ctx,
    ip: ClientIp,
    key: &str,
    body: &PutSettingRequest,
) -> Result<(), AppError> {
    let key = SettingKey::from_str(key)?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let old: Option<Value> =
        sqlx::query_scalar("select value from governance.settings where key = $1 for update")
            .bind(key.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
    set_setting(&mut tx, key, &body.value, ctx.actor.user_id()).await?;
    let change = Change {
        action: "settings.change",
        target: "setting",
        key: key.as_str(),
        before: json!({ "value": old.unwrap_or_else(|| key.default_value()) }),
        after: json!({ "value": body.value }),
        reason: reason(&body.reason)?,
    };
    audit(&mut tx, ctx, ip, change).await?;
    tx.commit().await.map_err(db_err)?;
    cache_forget(key.as_str());
    Ok(())
}

async fn flags(state: &AppState) -> Result<Vec<FlagDto>, AppError> {
    let mut conn = state.db.acquire().await?;
    let rows: Vec<(String, bool, String, OffsetDateTime)> = sqlx::query_as(
        "select key, enabled, description, updated_at from governance.feature_flags",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let list = Flag::ALL.iter().map(|flag| {
        let row = rows.iter().find(|row| row.0 == flag.as_str());
        let (enabled, description, at) = row.map_or(
            (flag.default_enabled(), "", OffsetDateTime::UNIX_EPOCH),
            |row| (row.1, row.2.as_str(), row.3),
        );
        FlagDto {
            key: flag.as_str().to_owned(),
            enabled,
            description: description.to_owned(),
            updated_at: Timestamp::from_offset(at),
        }
    });
    Ok(list.collect())
}

async fn change_flag(
    state: &AppState,
    ctx: Ctx,
    ip: ClientIp,
    key: &str,
    body: &PutFlagRequest,
) -> Result<(), AppError> {
    let flag = Flag::from_str(key)?;
    let reason = reason(&body.reason)?;
    let mut conn = state.db.acquire().await?;
    let mut tx = conn.begin().await.map_err(db_err)?;
    let old: Option<bool> = sqlx::query_scalar(
        "select enabled from governance.feature_flags where key = $1 for update",
    )
    .bind(flag.as_str())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_err)?;
    set_flag(&mut tx, flag, body.enabled, ctx.actor.user_id()).await?;
    let change = Change {
        action: "flags.change",
        target: "flag",
        key: flag.as_str(),
        before: json!({ "enabled": old.unwrap_or_else(|| flag.default_enabled()) }),
        after: json!({ "enabled": body.enabled }),
        reason,
    };
    audit(&mut tx, ctx, ip, change).await?;
    tx.commit().await.map_err(db_err)?;
    cache_forget(flag.as_str());
    Ok(())
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/settings",
    responses((status = 200, description = "Every setting", body = Vec<SettingDto>))
)]
pub async fn list_settings(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::SettingsManage as u8 }>,
) -> Response {
    match settings(&state).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/settings/{key}",
    params(("key" = String, Path, description = "Setting key")),
    request_body = PutSettingRequest,
    responses((status = 204, description = "Setting changed"))
)]
pub async fn put_setting(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::SettingsManage as u8 }>,
    _: FreshMfa,
    Extension(ip): Extension<ClientIp>,
    Path(key): Path<String>,
    Json(body): Json<PutSettingRequest>,
) -> Response {
    let request_id = actor.ctx.request_id.clone();
    match change_setting(&state, actor.ctx, ip, &key, &body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/flags",
    responses((status = 200, description = "Every flag", body = Vec<FlagDto>))
)]
pub async fn list_flags(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::FlagsManage as u8 }>,
) -> Response {
    match flags(&state).await {
        Ok(list) => Json(list).into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[utoipa::path(
    put,
    path = "/api/v1/admin/flags/{key}",
    params(("key" = String, Path, description = "Flag key")),
    request_body = PutFlagRequest,
    responses((status = 204, description = "Flag changed"))
)]
pub async fn put_flag(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::FlagsManage as u8 }>,
    _: FreshMfa,
    Extension(ip): Extension<ClientIp>,
    Path(key): Path<String>,
    Json(body): Json<PutFlagRequest>,
) -> Response {
    let request_id = actor.ctx.request_id.clone();
    match change_flag(&state, actor.ctx, ip, &key, &body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => error_response(&error, &request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_settings, put_setting, list_flags, put_flag),
    components(schemas(SettingDto, PutSettingRequest, FlagDto, PutFlagRequest))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/admin/settings", get(list_settings))
        .route("/admin/settings/{key}", put(put_setting))
        .route("/admin/flags", get(list_flags))
        .route("/admin/flags/{key}", put(put_flag))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "governance",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["governance.bad_reason"],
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
            ("/api/v1/admin/settings", "get"),
            ("/api/v1/admin/settings/{key}", "put"),
            ("/api/v1/admin/flags", "get"),
            ("/api/v1/admin/flags/{key}", "put"),
        ];
        expected.sort_unstable();
        assert_eq!(declared, expected);
    }
}
