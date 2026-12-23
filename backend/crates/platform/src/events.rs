//! Domain events through the outbox (M0-29, INTEGRATION section 6):
//! one job per subscriber, inserted in the caller's transaction.

use kernel::{Clock, Event};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::jobs::{NewJob, enqueue};
use crate::module::Registry;

/// With full jitter up to 1 h (ALGORITHMS-MATH section 11) 60 attempts
/// last about a day, so an event survives an outage of several hours.
const EVENT_MAX_ATTEMPTS: u16 = 60;

/// Emit with a fresh `UUIDv7` event id.
///
/// # Errors
/// Propagates database and serialization errors.
pub async fn emit<E: Event>(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    event: &E,
) -> anyhow::Result<Uuid> {
    emit_with_id(conn, registry, clock, Uuid::now_v7(), event).await
}

/// Emit with a caller-chosen event id; redelivery deduplicates per
/// subscriber through the jobs partial unique index.
///
/// # Errors
/// Propagates database and serialization errors.
pub async fn emit_with_id<E: Event>(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    event_id: Uuid,
    event: &E,
) -> anyhow::Result<Uuid> {
    let payload = serde_json::json!({
        "event": E::KIND,
        "eventId": event_id,
        "occurredAt": clock.now(),
        "data": serde_json::to_value(event)?,
    });
    for handler_kind in registry.subscribers(E::KIND) {
        enqueue(
            conn,
            NewJob {
                kind: handler_kind,
                payload: payload.clone(),
                run_at: None,
                dedupe_key: Some(format!("{event_id}:{handler_kind}")),
                max_attempts: EVENT_MAX_ATTEMPTS,
            },
        )
        .await?;
    }
    Ok(event_id)
}
