//! Doors for the acceptance tests: thin ways to the functions that the handlers call.

use std::time::Duration;

use platform::AppState;
use platform::jobs::JobError;
use serde_json::Value;

use crate::parts::process::{self, Desk};
use crate::parts::serve;

fn desk(state: &AppState) -> Desk {
    Desk {
        db: state.db.clone(),
        clock: state.clock.clone(),
        ports: state.ports.clone(),
        registry: Some(state.registry.clone()),
    }
}

pub async fn run_job(state: &AppState, kind: &str, payload: Value) -> Result<(), JobError> {
    match kind {
        process::PROCESS => process::process(&desk(state), &payload, process::LIMIT).await,
        process::HIDE => process::hide(&desk(state), &payload).await,
        serve::ORPHANS => serve::orphans(&desk(state)).await,
        _ => Err(JobError::Permanent(anyhow::anyhow!("no job {kind}"))),
    }
}

pub async fn process_within(
    state: &AppState,
    payload: Value,
    limit: Duration,
) -> Result<(), JobError> {
    process::process(&desk(state), &payload, limit).await
}

pub fn crop(width: u32, height: u32) -> (u32, u32, u32, u32) {
    process::picture::crop(width, height)
}
