//! `audit_list` part: looking things up in the audit log (ID-03).

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use kernel::{AppError, Capability, Cursor, Timestamp};
use platform::access::Cap;
use platform::http::error_response;
use platform::{AppState, ModuleDef};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::api::db_err;
use crate::api::dto::{AuditActorDto, AuditItemDto, AuditPageDto};

/// So many rows are on one page.
const PAGE: usize = 50;
/// The longest range.
const RANGE: Duration = Duration::days(92);

fn bad(field: &str) -> AppError {
    let fields = BTreeMap::from([(field.to_owned(), "not possible")]);
    AppError::invalid("governance.bad_filter", fields)
}

/// This part of the question, if it is there and can be read.
fn read<T: DeserializeOwned>(
    query: &HashMap<String, String>,
    field: &str,
) -> Result<Option<T>, AppError> {
    let text = query.get(field);
    text.map(|text| serde_json::from_value(json!(text)).map_err(|_| bad(field)))
        .transpose()
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    at: OffsetDateTime,
    actor_id: Option<Uuid>,
    action: String,
    target_type: String,
    target_id: String,
    reason: Option<String>,
    before: Option<Value>,
    after: Option<Value>,
}

async fn rows(state: &AppState, query: &HashMap<String, String>) -> Result<Vec<Row>, AppError> {
    let actor: Option<Uuid> = read(query, "actor")?;
    let to = read::<Timestamp>(query, "to")?.map(|t| t.as_offset());
    let end = to.unwrap_or_else(|| state.clock.now().as_offset());
    let from = read::<Timestamp>(query, "from")?.map(|t| t.as_offset());
    let from = from.unwrap_or(end - RANGE);
    if !(Duration::ZERO..=RANGE).contains(&(end - from)) {
        return Err(bad("from"));
    }
    let (kind, id) = match query.get("target") {
        Some(target) => match target.split_once(':') {
            Some((kind, id)) => (Some(kind), Some(id)),
            None => (Some(target.as_str()), None),
        },
        None => (None, None),
    };
    let after: Option<(Timestamp, i64)> = match query.get("cursor") {
        Some(cursor) => Some(Cursor::from_raw(cursor).decode()?),
        None => None,
    };
    let mut conn = state.db.acquire().await?;
    sqlx::query_as(
        "select id, at, actor_id, action, target_type, target_id, reason, before, after
         from governance.audit_log
         where at >= $1 and ($2::timestamptz is null or at < $2)
             and ($3::uuid is null or actor_id = $3)
             and ($4::text is null or action = $4)
             and ($5::text is null or target_type = $5)
             and ($6::text is null or target_id = $6)
             and ($7::timestamptz is null or (at, id) < ($7, $8))
         order by at desc, id desc limit 51",
    )
    .bind(from)
    .bind(to)
    .bind(actor)
    .bind(query.get("action"))
    .bind(kind)
    .bind(id)
    .bind(after.map(|(at, _)| at.as_offset()))
    .bind(after.map(|(_, id)| id))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)
}

fn page(mut rows: Vec<Row>) -> AuditPageDto {
    let more = rows.get(PAGE).is_some();
    rows.truncate(PAGE);
    let last = rows.last().filter(|_| more);
    let next_cursor = last.map(|row| {
        let place = (Timestamp::from_offset(row.at), row.id);
        Cursor::encode(&place).as_str().to_owned()
    });
    let items = rows.into_iter().map(|row| AuditItemDto {
        id: row.id,
        at: Timestamp::from_offset(row.at),
        actor: AuditActorDto {
            id: row.actor_id,
            handle: None,
        },
        action: row.action,
        target_type: row.target_type,
        target_id: row.target_id,
        reason: row.reason,
        before: row.before,
        after: row.after,
    });
    AuditPageDto {
        items: items.collect(),
        next_cursor,
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/admin/audit",
    params(
        ("actor" = Option<String>, Query, description = "Actor id"),
        ("action" = Option<String>, Query, description = "Action"),
        ("target" = Option<String>, Query, description = "Target"),
        ("from" = Option<String>, Query, description = "From time"),
        ("to" = Option<String>, Query, description = "To time"),
        ("cursor" = Option<String>, Query, description = "Cursor")
    ),
    responses((status = 200, description = "Audit rows", body = AuditPageDto))
)]
pub async fn list_audit(
    State(state): State<AppState>,
    Cap(actor): Cap<{ Capability::AuditView as u8 }>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match rows(&state, &query).await {
        Ok(rows) => Json(page(rows)).into_response(),
        Err(error) => error_response(&error, &actor.ctx.request_id),
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_audit),
    components(schemas(AuditPageDto, AuditItemDto, AuditActorDto))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/admin/audit", get(list_audit))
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
        error_codes: &["governance.bad_filter"],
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
            ("/api/v1/admin/audit", "get"),
        ];
        expected.sort_unstable();
        assert_eq!(declared, expected);
    }
}
