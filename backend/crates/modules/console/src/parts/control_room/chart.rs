//! The 24-hour chart: 96 whole steps of 15 minutes.

use kernel::{AppError, Timestamp};
use platform::AppState;
use stats::api::{SampleKey, samples};
use time::{Duration, OffsetDateTime};

use crate::api::dto::{Reads24hDto, ReadsPointDto};

const STEPS: usize = 96;
const STEP_SECS: i64 = 900;
const STEP: Duration = Duration::seconds(STEP_SECS);

/// A half goes up.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(mean: f64) -> u32 {
    (mean + 0.5).floor() as u32
}

/// A step without a sample stays `null`: the line has a gap and does not lie.
pub async fn points(state: &AppState, now: Timestamp) -> Result<Reads24hDto, AppError> {
    let second = now.as_offset().unix_timestamp();
    let end = OffsetDateTime::from_unix_timestamp(second - second.rem_euclid(STEP_SECS))
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    let first = end - Duration::DAY;
    let mut conn = state.db.acquire().await?;
    let from = Timestamp::from_offset(first);
    let rows = samples(&mut conn, SampleKey::ReadersOnline, from).await?;
    let mut sums = [(0.0, 0_u32); STEPS];
    for row in rows {
        let step = (row.at.as_offset() - first).whole_seconds() / STEP_SECS;
        let step = usize::try_from(step).ok();
        if let Some((sum, count)) = step.and_then(|step| sums.get_mut(step)) {
            *sum += row.value;
            *count += 1;
        }
    }
    let mut at = first;
    let points = sums
        .into_iter()
        .map(|(sum, count)| {
            let point = ReadsPointDto {
                at: Timestamp::from_offset(at),
                value: (count > 0).then(|| whole(sum / f64::from(count))),
            };
            at += STEP;
            point
        })
        .collect();
    Ok(Reads24hDto { points })
}
