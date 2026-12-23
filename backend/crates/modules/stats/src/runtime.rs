//! The reads that wait for the database, and the task that stores them (M0-31).

use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kernel::{AppError, ChapterId};
use platform::AppState;
use time::Date;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::api::{
    Aggregator, IngestOutcome, ReadBeacon, ViewerKey, ensure_partitions, flush, vietnam_day,
};

/// A flush without an answer by then counts as failed. Trying it again is safe even if it
/// was committed: `stats.read_dedupe` still holds its reads.
const FLUSH_LIMIT: Duration = Duration::from_secs(120);
/// `vocuc serve` aborts a task 10 s after it told it to stop. Ending before that leaves
/// time to log what was lost.
const STOP_LIMIT: Duration = Duration::from_secs(8);
/// `stats.ensure_read_partitions` keeps the partitions of the two days before today.
const KEPT_DAYS: time::Duration = time::Duration::days(2);

static READS: LazyLock<ReadBuffer> = LazyLock::new(ReadBuffer::default);

type Read = (Date, ViewerKey, ChapterId);

/// Memory is bounded: the aggregator refuses reads over its cap, and one batch of at most
/// that size is with the flush.
#[derive(Default)]
struct ReadBuffer {
    waiting: Aggregator,
    /// Reads of the running flush.
    storing: AtomicUsize,
    /// Reads given up since the last log line about them.
    dropped: AtomicUsize,
    full: Notify,
}

impl ReadBuffer {
    fn add(&self, beacon: ReadBeacon) {
        if self.waiting.ingest(beacon) == IngestOutcome::FlushNeeded {
            self.drop_reads(1);
            self.full.notify_one();
        }
    }

    fn drop_reads(&self, count: usize) {
        self.dropped.fetch_add(count, Ordering::Relaxed);
    }

    /// The one log line about lost reads: a drop is never silent.
    fn report_dropped(&self) {
        let dropped = self.dropped.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            tracing::warn!(dropped, "reads were dropped");
        }
    }

    /// Gives up every read that is not stored yet.
    fn drop_all(&self) {
        self.drop_reads(self.waiting.take().len() + self.storing.swap(0, Ordering::Relaxed));
        self.report_dropped();
    }
}

/// Counts a read at the next flush. Memory only; never waits for the database.
pub fn record(beacon: ReadBeacon) {
    READS.add(beacon);
}

/// The background task `stats.flush`.
pub fn run(state: AppState, token: CancellationToken) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move { run_with(&state, &READS, &token, STOP_LIMIT).await })
}

async fn run_with(
    state: &AppState,
    buffer: &ReadBuffer,
    token: &CancellationToken,
    stop_limit: Duration,
) {
    let overdue = async {
        token.cancelled().await;
        tokio::time::sleep(stop_limit).await;
    };
    tokio::select! {
        () = flush_until_cancelled(state, buffer, token) => {}
        () = overdue => buffer.drop_all(),
    }
}

async fn flush_until_cancelled(state: &AppState, buffer: &ReadBuffer, token: &CancellationToken) {
    let period = Duration::from_secs(state.config.stats_flush_secs);
    let mut flusher = Flusher {
        state,
        buffer,
        last_worked: None,
    };
    loop {
        tokio::select! {
            biased;
            () = token.cancelled() => break,
            // After a failure the next try waits for the timer, however many reads arrive.
            () = buffer.full.notified(), if flusher.last_worked != Some(false) => {}
            () = tokio::time::sleep(period) => {}
        }
        flusher.flush(false).await;
    }
    flusher.flush(true).await;
}

struct Flusher<'a> {
    state: &'a AppState,
    buffer: &'a ReadBuffer,
    /// `None` until a flush had something to store.
    last_worked: Option<bool>,
}

impl Flusher<'_> {
    /// Stores the waiting reads. A failed batch goes back into the buffer, except when the
    /// task is stopping: then nothing would try it again.
    async fn flush(&mut self, stopping: bool) {
        let today = vietnam_day(self.state.clock.now());
        let mut batch = self.buffer.waiting.take();
        let taken = batch.len();
        batch.retain(|(day, _, _)| *day >= today - KEPT_DAYS);
        self.buffer.drop_reads(taken - batch.len());

        if !batch.is_empty() {
            self.buffer.storing.store(batch.len(), Ordering::Relaxed);
            let stored = tokio::time::timeout(FLUSH_LIMIT, self.store(today, batch.clone()))
                .await
                .unwrap_or_else(|_| Err(AppError::internal(anyhow::anyhow!("no answer in time"))));
            self.last_worked = Some(stored.is_ok());
            if let Err(error) = stored {
                tracing::error!(cause = %cause(error), "reads were not stored");
                self.buffer.drop_reads(if stopping {
                    batch.len()
                } else {
                    self.buffer.waiting.put_back(batch)
                });
            }
            self.buffer.storing.store(0, Ordering::Relaxed);
        }
        self.buffer.report_dropped();
    }

    async fn store(&self, today: Date, batch: Vec<Read>) -> Result<(), AppError> {
        let db = &self.state.db;
        if self.last_worked != Some(true) {
            // Reads from before midnight need their own partition on a new database.
            let oldest = batch.iter().fold(today, |day, read| day.min(read.0));
            ensure_partitions(db, oldest).await?;
            ensure_partitions(db, today).await?;
        }
        flush(db, batch).await?;
        Ok(())
    }
}

/// The error with its causes in the `Display` form: `Debug` would print refused rows.
fn cause(error: AppError) -> String {
    format!("{:#}", anyhow::Error::from(error))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use kernel::{SystemClock, Timestamp};
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};

    use super::*;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Log {
        /// Collects what this thread logs while the guard lives.
        fn start() -> (Self, tracing::subscriber::DefaultGuard) {
            let log = Self::default();
            let writer = log.clone();
            let subscriber = platform::json_subscriber("warn", move || writer.clone());
            (log, tracing::subscriber::set_default(subscriber))
        }

        fn lines(&self) -> Vec<serde_json::Value> {
            let bytes = self.0.lock().unwrap();
            serde_json::Deserializer::from_slice(&bytes)
                .into_iter()
                .map(|line| line.expect("a JSON log line"))
                .collect()
        }

        fn failures(&self) -> Vec<String> {
            let lines = self.lines();
            let causes = lines.iter().filter_map(|line| line["cause"].as_str());
            causes.map(str::to_owned).collect()
        }

        fn dropped(&self) -> Vec<u64> {
            let lines = self.lines();
            lines
                .iter()
                .filter_map(|line| line["dropped"].as_u64())
                .collect()
        }
    }

    fn state(db: &TestDb) -> AppState {
        let env = [
            ("VOCUC_DATABASE_URL", "postgres://unused.example/db"),
            ("VOCUC_PUBLIC_ORIGIN", "https://truyen.example"),
            ("VOCUC_STATS_FLUSH_SECS", "3600"),
        ];
        let env: HashMap<_, _> = env.map(|(k, v)| (k.to_owned(), v.to_owned())).into();
        AppState {
            db: db.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&env).unwrap()),
            clock: Arc::new(SystemClock),
            registry: Arc::new(Registry::build(&[]).unwrap()),
        }
    }

    fn buffer(cap: usize) -> ReadBuffer {
        ReadBuffer {
            waiting: Aggregator::with_capacity(cap),
            ..ReadBuffer::default()
        }
    }

    fn add_reads(buffer: &ReadBuffer, count: usize) {
        for _ in 0..count {
            buffer.add(ReadBeacon {
                chapter_id: ChapterId::new(),
                viewer: ViewerKey([7; 16]),
                at: Timestamp::now(),
            });
        }
    }

    async fn until(what: &str, reached: impl Fn() -> bool) {
        let wait = async {
            while !reached() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), wait)
            .await
            .unwrap_or_else(|_| panic!("never happened: {what}"));
    }

    #[tokio::test]
    async fn a_full_buffer_does_not_hurry_the_next_try_after_a_failure() {
        let t = TestDb::new().await;
        sqlx::query("drop table stats.read_dedupe cascade")
            .execute(t.db.pool())
            .await
            .unwrap();
        let (log, _guard) = Log::start();
        let (state, buffer, token) = (state(&t), buffer(2), CancellationToken::new());
        let scenario = async {
            add_reads(&buffer, 3);
            until("the first failure", || log.failures().len() == 1).await;
            assert_eq!(buffer.waiting.len(), 2, "the batch went back");
            add_reads(&buffer, 4);
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(log.failures().len(), 1, "no try before the timer");
            token.cancel();
        };
        tokio::join!(run_with(&state, &buffer, &token, STOP_LIMIT), scenario);

        let failures = log.failures();
        assert_eq!(failures.len(), 2, "one last try: {failures:?}");
        assert!(failures[0].contains("read_dedupe"), "{failures:?}");
        // First the one over the cap, then four over the cap and the two of the last batch.
        assert_eq!(log.dropped(), vec![1, 6]);
        assert!(buffer.waiting.is_empty());
    }

    #[tokio::test]
    async fn a_flush_that_hangs_at_the_stop_is_given_up_and_reported() {
        let t = TestDb::new().await;
        let mut blocker = t.db.pool().begin().await.unwrap();
        sqlx::query(
            "select pg_advisory_xact_lock(hashtextextended('stats.ensure_read_partitions', 0))",
        )
        .execute(&mut *blocker)
        .await
        .unwrap();
        let (log, _guard) = Log::start();
        let (state, buffer, token) = (state(&t), buffer(3), CancellationToken::new());
        let scenario = async {
            add_reads(&buffer, 4);
            until("the flush runs", || {
                buffer.storing.load(Ordering::Relaxed) == 3
            })
            .await;
            add_reads(&buffer, 5);
            token.cancel();
        };
        tokio::join!(
            run_with(&state, &buffer, &token, Duration::from_millis(300)),
            scenario
        );
        // Three in the hanging flush, three waiting, and one and two over the cap.
        assert_eq!(log.dropped(), vec![3 + 3 + 1 + 2]);
        blocker.rollback().await.unwrap();
    }
}
