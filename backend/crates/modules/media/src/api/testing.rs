//! Thin doors for the acceptance tests (MD-01), behind the `testing`
//! feature and never in the binary: the functions the handlers and
//! jobs call, with no logic of their own.

use std::time::Duration;

use platform::jobs::{JobContext, JobError};
use serde_json::Value;

/// `media.process` with another limit than 20 s.
pub async fn process_within(
    job: JobContext,
    payload: Value,
    limit: Duration,
) -> Result<(), JobError> {
    crate::parts::process::process_within(job, payload, limit).await
}

/// The largest 2:3 part of a picture: `x, y, width, height`.
#[must_use]
pub fn crop(width: u32, height: u32) -> (u32, u32, u32, u32) {
    crate::parts::process::crop(width, height)
}
