//! Acceptance tests for MD-01 when no connection to the database is free: every job and every
//! handler takes its own with `Db::acquire` (OP-02), so the log names the reason.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/`.

use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use futures::future::join_all;
use kernel::MediaId;
use platform::Db;
use platform::jobs::JobError;
use serde_json::json;
use sqlx::Postgres;
use sqlx::pool::PoolConnection;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

use super::picture::cover;
use super::site::*;

/// What `Db::acquire` says. The pool itself only knows that it has waited in vain.
const REASON: &str = "all connections are in use";

/// The causes in the log of this thread.
#[derive(Clone, Default)]
pub struct Causes(Arc<Mutex<Vec<String>>>);

impl Causes {
    /// Exactly one line names this reason.
    #[track_caller]
    pub fn assert_once(&self, reason: &str) {
        let seen = self.0.lock().unwrap();
        let times = seen.iter().filter(|c| c.contains(reason)).count();
        assert_eq!(times, 1, "{reason}: {seen:?}");
    }

    #[track_caller]
    fn assert_reason(&self, least: usize, name: &str) {
        let seen = std::mem::take(&mut *self.0.lock().unwrap());
        assert!(seen.len() >= least, "{name}: {seen:?}");
        assert!(seen.iter().all(|c| c.contains(REASON)), "{name}: {seen:?}");
    }
}

impl Visit for Causes {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "cause" {
            self.0.lock().unwrap().push(format!("{value:?}"));
        }
    }
}

impl Subscriber for Causes {
    fn enabled(&self, about: &Metadata<'_>) -> bool {
        about.is_event() && *about.level() == Level::ERROR
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

async fn every_connection(db: Db) -> Vec<PoolConnection<Postgres>> {
    let mut all = Vec::new();
    for _ in 0..db.pool().options().get_max_connections() {
        all.push(db.acquire().await.expect("nobody holds a connection"));
    }
    all
}

#[tokio::test]
async fn full_pool_has_its_reason() {
    let causes = Causes::default();
    let _log = tracing::subscriber::set_default(causes.clone());
    let site = Site::new().await;
    let chi = author();
    let ready = site.processed(&chi, &cover(70)).await;
    let id = ready["id"].as_str().unwrap();
    // One job of each kind: the sizes of a new picture, those of a blocked one, the clean-up.
    site.accepted(&chi, &cover(71)).await;
    let mut conn = site.state.db.acquire().await.unwrap();
    let blocked = MediaId::from_uuid(id.parse().unwrap());
    let done = media::api::block(&mut conn, blocked).await;
    done.expect("block");
    drop(conn);
    let mut work = site.waiting().await;
    assert!(work.len() >= 2, "{work:?}");
    work.push((0, "media.orphans".to_owned(), json!({})));
    let before = site.stored().await;
    let file = cover(72);

    let all = every_connection(site.state.db.clone()).await;
    let jobs = work.into_iter().map(|(_, kind, payload)| {
        let job = site.begin(&kind, payload);
        async move { (kind, job.await) }
    });
    let address = url(&ready, "m");
    let (jobs, sent, state, size) = futures::join!(
        soon("the jobs", join_all(jobs)),
        site.offer(&chi, &file),
        site.look(&chi, id),
        site.get(&address),
    );
    drop(all);
    for (kind, done) in jobs {
        let Err(JobError::Retry(cause)) = done else {
            panic!("{kind} must be tried again");
        };
        let cause = format!("{cause:#}");
        assert!(cause.contains(REASON), "{kind}: {cause}");
    }
    for (name, answer) in [("upload", sent), ("state", state), ("size", size)] {
        answer.assert_is(500, "internal.error", name);
    }
    causes.assert_reason(3, "three requests");

    // No connection is held while the body is read: this one takes them all before it comes.
    let held = Arc::new(Mutex::new(Vec::new()));
    let (db, taken) = (site.state.db.clone(), held.clone());
    let bytes = Bytes::from(file.clone());
    let body = futures::stream::once(async move {
        let all = every_connection(db).await;
        *taken.lock().unwrap() = all;
        Ok::<_, axum::Error>(bytes)
    });
    let body = Body::from_stream(body);
    let request = upload(&chi, file.len(), &sha(&file), body);
    let answer = site.send(request).await;
    held.lock().unwrap().clear();
    answer.assert_is(500, "internal.error", "after the body");
    causes.assert_reason(1, "after the body");
    assert_eq!(site.stored().await, before, "something was stored");
}
