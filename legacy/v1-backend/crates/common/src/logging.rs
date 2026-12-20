//! Structured JSON logging setup.
//!
//! Every log line carries `service`, `version`, and `env` fields. Request
//! handling adds `request_id` via the API middleware. Never log PII or
//! secrets — log IDs instead.

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// Install the global tracing subscriber (JSON, env-controlled verbosity).
pub fn init() {
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::registry()
        .with(env_filter)
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_current_span(true)
                .with_span_list(true),
        )
        .init();
}
