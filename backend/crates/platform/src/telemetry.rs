//! Structured JSON logs from the first line.

use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::{EnvFilter, fmt};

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

/// Install the JSON subscriber globally (stdout). Safe to call twice.
pub fn init_telemetry(level: &str) {
    let _ = tracing::subscriber::set_global_default(json_subscriber(level, std::io::stdout));
}
