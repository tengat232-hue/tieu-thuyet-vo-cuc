//! Structured JSON logs from the first line, written by a thread of their
//! own (OP-02): a slow disk never holds up a request. When the queue is
//! full, lines are dropped and counted, and the count is logged once a
//! minute.

use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::{EnvFilter, fmt};

/// Lines the log queue holds, besides the one in the hand of its thread.
pub const LOG_QUEUE_LINES: usize = 10_000;

/// How often the count of dropped lines is written, at most.
pub const LOG_DROP_REPORT: Duration = Duration::from_secs(60);

enum Message {
    Line(Vec<u8>),
    /// Everything before this is out, the count too; then answer.
    Flush(mpsc::Sender<()>),
}

/// The writing end of the log queue. `Clone`, and a `MakeWriter`: one
/// `write` is one line, and it never waits for the disk.
#[derive(Clone)]
pub struct LogQueue {
    sender: mpsc::SyncSender<Message>,
    dropped: Arc<AtomicU64>,
}

impl LogQueue {
    /// All lines dropped since the start.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::SeqCst)
    }

    /// True when everything written before is out, the count of dropped
    /// lines too, within `limit`.
    #[must_use]
    pub fn flush(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let (done, answered) = mpsc::channel();
        let mut message = Message::Flush(done);
        loop {
            match self.sender.try_send(message) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Full(back)) => {
                    message = back;
                    if Instant::now() >= deadline {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(mpsc::TrySendError::Disconnected(_)) => return true,
            }
        }
        let left = deadline.saturating_duration_since(Instant::now());
        answered.recv_timeout(left).is_ok()
    }
}

impl Write for LogQueue {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.sender.try_send(Message::Line(buf.to_vec())).is_err() {
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogQueue {
    type Writer = Self;

    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}

/// The queue with the production size and period.
pub fn queued<W>(out: W) -> LogQueue
where
    W: Write + Send + 'static,
{
    queued_with(out, LOG_QUEUE_LINES, LOG_DROP_REPORT)
}

/// A log queue of `lines` lines in front of `out`, with the count of
/// dropped lines written at most once in `report`.
pub fn queued_with<W>(out: W, lines: usize, report: Duration) -> LogQueue
where
    W: Write + Send + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(lines);
    let dropped = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&dropped);
    std::thread::spawn(move || write_lines(out, &receiver, &counted, report));
    LogQueue { sender, dropped }
}

/// The thread of the log: it takes the next line only when the last one is
/// written. A line that cannot be written is given up; the thread goes on.
fn write_lines<W: Write>(
    mut out: W,
    receiver: &mpsc::Receiver<Message>,
    dropped: &AtomicU64,
    report: Duration,
) {
    let mut reported = 0_u64;
    let mut next_report = Instant::now() + report;
    loop {
        let waiting = dropped.load(Ordering::SeqCst) - reported;
        let message = if waiting > 0 {
            match receiver.recv_timeout(next_report.saturating_duration_since(Instant::now())) {
                Ok(message) => Some(message),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match receiver.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            }
        };
        match message {
            Some(Message::Line(line)) => {
                let _ = out.write_all(&line);
                let _ = out.flush();
            }
            Some(Message::Flush(done)) => {
                // The count goes out with the flush, period or not.
                reported = write_count(&mut out, dropped, reported);
                next_report = Instant::now() + report;
                let _ = done.send(());
                continue;
            }
            None => {}
        }
        if dropped.load(Ordering::SeqCst) > reported && Instant::now() >= next_report {
            reported = write_count(&mut out, dropped, reported);
            next_report = Instant::now() + report;
        }
    }
}

/// One line with the number dropped since the last count, written by the
/// thread itself. Never 0.
fn write_count<W: Write>(out: &mut W, dropped: &AtomicU64, reported: u64) -> u64 {
    let total = dropped.load(Ordering::SeqCst);
    if total > reported {
        let timestamp = time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        let line = format!(
            "{{\"timestamp\":\"{timestamp}\",\"level\":\"WARN\",\"message\":\"log lines dropped\",\"dropped\":{}}}\n",
            total - reported
        );
        let _ = out.write_all(line.as_bytes());
        let _ = out.flush();
    }
    total
}

/// Build the JSON subscriber: one object per line with `timestamp`
/// (RFC 3339), `level`, `target`, `message`, event fields and `span`.
pub fn json_subscriber<W>(level: &str, writer: W) -> impl tracing::Subscriber + Send + Sync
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

static INSTALLED: OnceLock<LogQueue> = OnceLock::new();

/// Install the JSON subscriber globally (stdout, through the queue).
/// Safe to call twice.
pub fn init_telemetry(level: &str) {
    let queue = INSTALLED.get_or_init(|| queued(io::stdout()));
    let _ = tracing::subscriber::set_global_default(json_subscriber(level, queue.clone()));
}

/// Write the rest of the installed log, for at most `limit`; true when
/// everything is out. The program calls it before its end.
#[must_use]
pub fn flush_logs(limit: Duration) -> bool {
    INSTALLED.get().is_none_or(|queue| queue.flush(limit))
}
