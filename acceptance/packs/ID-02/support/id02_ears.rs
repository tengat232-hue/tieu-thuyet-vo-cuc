//! Hears everything that this thread logs while it lives, the SQL statements included
//! (sqlx reports each one, without its values). Needs a runtime with one thread.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use std::fmt::{Debug, Write};
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use crate::site::Site;

#[derive(Default)]
struct Heard {
    lines: Vec<String>,
    queries: Vec<String>,
}

struct Listener(Arc<Mutex<Heard>>);

#[derive(Default)]
struct Line {
    all: String,
    query: String,
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let name = field.name();
        write!(self.all, "{name}={value:?} ").expect("write to a text");
        if ["summary", "db.statement"].contains(&name) {
            write!(self.query, "{value:?} ").expect("write to a text");
        }
    }
}

impl Listener {
    fn note(&self, line: Line, is_query: bool) {
        let mut heard = self.0.lock().expect("the ears");
        heard.lines.push(line.all);
        if is_query {
            heard.queries.push(line.query);
        }
    }
}

impl Subscriber for Listener {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut line = Line::default();
        span.record(&mut line);
        self.note(line, false);
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, values: &Record<'_>) {
        let mut line = Line::default();
        values.record(&mut line);
        self.note(line, false);
    }
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut line = Line::default();
        event.record(&mut line);
        self.note(line, event.metadata().target() == "sqlx::query");
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

pub struct Ears {
    heard: Arc<Mutex<Heard>>,
    _guard: tracing::subscriber::DefaultGuard,
}

impl Ears {
    /// Proves on the way that they really hear.
    pub async fn open(site: &Site) -> Self {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let guard = tracing::subscriber::set_default(Listener(heard.clone()));
        let ears = Self {
            heard,
            _guard: guard,
        };
        let mut conn = site.state.db.pool().acquire().await.expect("a connection");
        ears.queries();
        for _ in 0..2 {
            sqlx::query("select 1").execute(&mut *conn).await.unwrap();
        }
        tracing::trace!(word = "Tiếng-Vang", "a line");
        let queries = ears.queries();
        assert_eq!(queries.len(), 2, "sqlx no longer reports its statements");
        assert!(queries[0].contains("select 1"), "{queries:?}");
        assert!(ears.text().contains("Tiếng-Vang"), "the ears are deaf");
        ears
    }

    /// The statements since the last call, in their order.
    pub fn queries(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.lock().expect("the ears").queries)
    }

    /// All lines so far.
    pub fn text(&self) -> String {
        self.heard.lock().expect("the ears").lines.join("\n")
    }
}
