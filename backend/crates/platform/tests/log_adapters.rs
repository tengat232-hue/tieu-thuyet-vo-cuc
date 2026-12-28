//! Unconfigured log adapters (PL-01, chief engineer decision on issue #326):
//! one log line each, and never the address, subject, text or URL.
//!
//! This file holds exactly one test function and is its own process, so the
//! global subscriber below cannot be disturbed by other tests.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use platform::ports::{
    Alert, Alerter, CdnPurger, LogAlerter, LogCdnPurger, LogMailer, Mail, Mailer,
};
use tracing::field::{Field, Visit};
use tracing::{Event, Id, Metadata, Subscriber};

/// Collects every event with all its fields into a shared buffer, one per line
/// (OP-02): an address in a field of its own is a leak like one in the message.
struct BufferSubscriber {
    lines: Arc<Mutex<Vec<String>>>,
}

struct MessageVisitor(String);

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

impl Subscriber for BufferSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = MessageVisitor(String::new());
        event.record(&mut visitor);
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(visitor.0);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[tokio::test(flavor = "current_thread")]
async fn unconfigured_adapters_log_one_line_without_content() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    tracing::subscriber::set_global_default(BufferSubscriber {
        lines: Arc::clone(&lines),
    })
    .expect("global subscriber is set once in this process");

    // The recorder keeps text, numbers and `Debug` values of any field.
    tracing::info!(to = "a-text", size = 4711, address = ?Some("a-value"), "probe");
    {
        let mut lines = lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(lines.len(), 1, "{lines:?}");
        for part in ["a-text", "4711", "a-value", "probe"] {
            assert!(lines[0].contains(part), "{part} is lost: {lines:?}");
        }
        lines.clear();
    }

    LogMailer
        .send(Mail {
            to: "reader-secret@example.com".to_owned(),
            subject: "secret subject".to_owned(),
            text: "secret mail text".to_owned(),
        })
        .await
        .expect("unconfigured mailer succeeds");
    LogAlerter
        .alert(Alert {
            text: "secret alert text".to_owned(),
        })
        .await
        .expect("unconfigured alerter succeeds");
    LogCdnPurger
        .purge(&["https://example.com/secret-path".to_owned()])
        .await
        .expect("unconfigured cdn purger succeeds");

    let lines = lines
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(lines.len(), 3, "exactly one log line each: {lines:?}");
    let joined = lines.join("\n");
    for secret in [
        "reader-secret@example.com",
        "secret subject",
        "secret mail text",
        "secret alert text",
        "secret-path",
    ] {
        assert!(
            !joined.contains(secret),
            "log line leaks {secret:?}: {joined}"
        );
    }
}
