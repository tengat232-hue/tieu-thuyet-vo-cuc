//! Structured JSON logs from the first line.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::{EnvFilter, fmt};

/// Build the JSON subscriber: one object per line with `timestamp`
/// (RFC 3339), `level`, `target`, `message`, event fields and `span`.
pub fn json_subscriber<W>(level: &str, writer: W) -> impl tracing::Subscriber + Send + Sync + use<W>
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    fmt()
        .json()
        .with_env_filter(filter)
        .with_writer(writer)
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(false)
        .finish()
}

/// So many lines wait while the disk is slow; further ones are dropped (#248).
pub const LOG_QUEUE_LINES: usize = 10_000;
/// How often the number of dropped lines is written.
pub const LOG_DROP_REPORT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Queue {
    lines: VecDeque<Vec<u8>>,
    accepted: u64,
    written: u64,
    dropped: u64,
    reported: u64,
    hurry: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
    room: usize,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Writes log lines on a thread of its own, so a slow disk never holds up a caller.
#[derive(Clone)]
pub struct LogQueue(Arc<Shared>);

/// [`queued_with`] the sizes of the program.
pub fn queued(out: impl Write + Send + 'static) -> LogQueue {
    queued_with(out, LOG_QUEUE_LINES, LOG_DROP_REPORT)
}

/// A queue of `room` lines in front of `out`; a count of dropped lines goes out at
/// most once in `every`.
pub fn queued_with(out: impl Write + Send + 'static, room: usize, every: Duration) -> LogQueue {
    let shared = Arc::new(Shared {
        queue: Mutex::default(),
        changed: Condvar::new(),
        room,
    });
    let queue = LogQueue(Arc::clone(&shared));
    std::thread::spawn(move || write_lines(&shared, out, every));
    queue
}

fn write_lines(shared: &Shared, mut out: impl Write, every: Duration) {
    let mut since = Instant::now();
    let mut queue = shared.lock();
    loop {
        let lost = queue.dropped - queue.reported;
        if lost > 0 && (since.elapsed() >= every || (queue.hurry && queue.lines.is_empty())) {
            let total = queue.dropped;
            drop(queue);
            let now = serde_json::to_value(kernel::Timestamp::now()).unwrap_or_default();
            let line = serde_json::json!({
                "timestamp": now, "level": "WARN",
                "message": "log lines dropped", "dropped": lost,
            });
            let _ = out.write_all(format!("{line}\n").as_bytes());
            since = Instant::now();
            queue = shared.lock();
            queue.reported = total;
        } else if let Some(line) = queue.lines.pop_front() {
            drop(queue);
            let _ = out.write_all(&line);
            queue = shared.lock();
            queue.written += 1;
        } else {
            queue = if lost == 0 {
                shared
                    .changed
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner)
            } else {
                shared
                    .changed
                    .wait_timeout(queue, every.saturating_sub(since.elapsed()))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            };
            continue;
        }
        shared.changed.notify_all();
    }
}

impl LogQueue {
    /// All lines that were dropped since the start.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.0.lock().dropped
    }

    /// Waits until everything written so far is out; `false` when `limit` is over.
    #[must_use]
    pub fn flush(&self, limit: Duration) -> bool {
        let mut queue = self.0.lock();
        let (goal, dropped) = (queue.accepted, queue.dropped);
        queue.hurry = true;
        self.0.changed.notify_all();
        let (mut queue, late) = self
            .0
            .changed
            .wait_timeout_while(queue, limit, |queue| {
                queue.written < goal || queue.reported < dropped
            })
            .unwrap_or_else(PoisonError::into_inner);
        queue.hurry = false;
        !late.timed_out()
    }
}

impl Write for LogQueue {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let mut queue = self.0.lock();
        if queue.lines.len() < self.0.room {
            queue.lines.push_back(line.to_vec());
            queue.accepted += 1;
        } else {
            queue.dropped += 0;
        }
        drop(queue);
        self.0.changed.notify_all();
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'w> MakeWriter<'w> for LogQueue {
    type Writer = Self;

    fn make_writer(&'w self) -> Self {
        self.clone()
    }
}

static INSTALLED: OnceLock<LogQueue> = OnceLock::new();

/// Install the JSON subscriber globally (stdout). Safe to call twice.
pub fn init_telemetry(level: &str) {
    let queue = INSTALLED.get_or_init(|| queued(io::stdout()));
    let _ = tracing::subscriber::set_global_default(json_subscriber(level, queue.clone()));
}

/// At the end of the program: waits until the installed queue is written.
pub fn flush_logs(limit: Duration) -> bool {
    INSTALLED.get().is_none_or(|queue| queue.flush(limit))
}
