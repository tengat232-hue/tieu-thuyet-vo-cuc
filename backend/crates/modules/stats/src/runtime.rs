//! Background flush runtime (M0-31).

use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::Duration;

use platform::AppState;
use platform::db::Db;
use platform::module::BackgroundDef;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::api::{Aggregator, flush};

static AGG: OnceLock<Aggregator> = OnceLock::new();
static FLUSH_NOTIFY: OnceLock<Notify> = OnceLock::new();

pub fn aggregator() -> &'static Aggregator {
    AGG.get_or_init(Aggregator::new)
}

pub fn notify_flush() {
    FLUSH_NOTIFY.get_or_init(Notify::new).notify_one();
}

async fn flush_pending(db: &Db) {
    let batch = aggregator().take();
    if batch.is_empty() {
        return;
    }
    let _ = flush(db, batch).await;
}

fn run_flush(
    state: AppState,
    token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
    Box::pin(async move {
        let notify = FLUSH_NOTIFY.get_or_init(Notify::new);
        let mut interval =
            tokio::time::interval(Duration::from_secs(state.config.stats_flush_secs));
        interval.tick().await;
        loop {
            tokio::select! {
                () = token.cancelled() => {
                    flush_pending(&state.db).await;
                    break;
                }
                _ = interval.tick() => {
                    flush_pending(&state.db).await;
                }
                () = notify.notified() => {
                    flush_pending(&state.db).await;
                }
            }
        }
    })
}

pub const BACKGROUND: &[BackgroundDef] = &[BackgroundDef {
    name: "stats.flush",
    run: run_flush,
}];
