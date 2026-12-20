//! Outbox event emission with fan-out (M0-29 verify stub, DO NOT MERGE).

use kernel::{Clock, Event};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::jobs::{NewJob, enqueue};
use crate::module::Registry;

pub async fn emit<E: Event>(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    event: &E,
) -> anyhow::Result<Uuid> {
    emit_with_id(conn, registry, clock, Uuid::now_v7(), event).await
}

pub async fn emit_with_id<E: Event>(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    event_id: Uuid,
    event: &E,
) -> anyhow::Result<Uuid> {
    let subs = registry.subscribers(E::KIND);
    if subs.is_empty() {
        return Ok(event_id);
    }
    let occurred_at = clock.now();
    let data = serde_json::to_value(event)?;
    let payload = json!({
        "event": E::KIND,
        "eventId": event_id.hyphenated().to_string(),
        "occurredAt": occurred_at,
        "data": data,
    });
    for &handler_kind in subs {
        enqueue(
            conn,
            NewJob {
                kind: handler_kind,
                payload: payload.clone(),
                run_at: None,
                dedupe_key: Some(format!("{}:{handler_kind}", event_id.hyphenated())),
                ..NewJob::default()
            },
        )
        .await?;
    }
    Ok(event_id)
}
