//! Background flush runtime (M0-31).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::future::BoxFuture;
use platform::AppState;
use platform::module::BackgroundDef;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::api::{Aggregator, IngestOutcome, ReadBeacon, ensure_partitions, flush, vietnam_day};

static AGGREGATOR: OnceLock<Aggregator> = OnceLock::new();
static OVER_CAP: AtomicUsize = AtomicUsize::new(0);
static FLUSH_NOW: Notify = Notify::const_new();

fn aggregator() -> &'static Aggregator {
    AGGREGATOR.get_or_init(Aggregator::new)
}

/// Takes one beacon; a full aggregator drops it and asks for a flush.
pub(crate) fn ingest(beacon: ReadBeacon) {
    if aggregator().ingest(beacon) == IngestOutcome::FlushNeeded {
        OVER_CAP.fetch_add(1, Ordering::Relaxed);
        FLUSH_NOW.notify_one();
    }
}

/// One flush. A failed batch goes back into the aggregator, unless this is the last flush.
async fn flush_pending(state: &AppState, last: bool) {
    let today = vietnam_day(state.clock.now());
    let oldest = today - Duration::from_secs(2 * 86_400);
    let mut batch = aggregator().take();
    let taken = batch.len();
    batch.retain(|(day, _, _)| *day >= oldest);
    let mut dropped = taken - batch.len() + OVER_CAP.swap(0, Ordering::Relaxed);
    if !batch.is_empty()
        && let Err(error) = flush(&state.db, batch.clone()).await
    {
        tracing::warn!(%error, reads = batch.len(), "read flush failed");
        dropped += if last {
            batch.len()
        } else {
            aggregator().restore(batch)
        };
        make_partitions(state).await;
    }
    if dropped > 0 {
        tracing::warn!(dropped, "reads dropped");
    }
}

async fn make_partitions(state: &AppState) {
    if let Err(error) = ensure_partitions(&state.db, vietnam_day(state.clock.now())).await {
        tracing::warn!(%error, "read partitions not ready");
    }
}

fn run_flush(state: AppState, token: CancellationToken) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        make_partitions(&state).await;
        let period = Duration::from_secs(state.config.stats_flush_secs);
        while !token.is_cancelled() {
            tokio::select! {
                () = token.cancelled() => {}
                () = tokio::time::sleep(period) => flush_pending(&state, false).await,
                () = FLUSH_NOW.notified() => flush_pending(&state, false).await,
            }
        }
        flush_pending(&state, true).await;
    })
}

pub(crate) const BACKGROUND: &[BackgroundDef] = &[BackgroundDef {
    name: "stats.flush",
    run: run_flush,
}];
