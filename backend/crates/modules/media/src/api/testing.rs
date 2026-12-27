//! Doors for the acceptance tests: thin ways to the functions that the handlers call.

use std::time::Duration;

use platform::jobs::{JobContext, JobError};
use serde_json::Value;

use crate::parts::process;

pub async fn process_within(
    job: JobContext,
    payload: Value,
    limit: Duration,
) -> Result<(), JobError> {
    process::process(&job, &payload, limit).await
}

pub fn crop(width: u32, height: u32) -> (u32, u32, u32, u32) {
    process::picture::crop(width, height)
}
