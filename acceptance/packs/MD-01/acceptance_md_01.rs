//! Acceptance tests for MD-01 in `media`, in one program: each mutant links it once. What
//! needs a process of its own is in `acceptance_md_01_alone.rs`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/md01_app.rs"]
mod app;
#[path = "support/md01_cover.rs"]
mod cover;
#[path = "support/md01_gc.rs"]
mod gc;
#[path = "support/md01_picture.rs"]
mod picture;
#[path = "support/md01_pool.rs"]
mod pool;
#[path = "support/md01_serve.rs"]
mod serve;
#[path = "support/md01_site.rs"]
mod site;
#[path = "support/md01_upload.rs"]
mod upload;

mod wiring {
    use std::sync::Arc;
    use std::time::Duration;

    use kernel::Timestamp;
    use platform::ports::FakeObjectStore;
    use serde_json::json;

    use super::picture;
    use super::site::*;

    /// The jobs as the worker of the program sees them.
    #[tokio::test]
    async fn jobs_run_in_the_worker() {
        // The worker has its own clock, so the pictures must be of today.
        let store = Arc::new(FakeObjectStore::default());
        let site = Site::with(store, Timestamp::now()).await;
        let chi = author();
        let daily = Duration::from_secs(DAY);
        let schedules = site.state.registry.schedules();
        let schedule = schedules.iter().find(|s| s.kind == "media.orphans");
        let schedule = schedule.expect("media.orphans has a schedule");
        assert!(schedule.every == Some(daily) || schedule.cron_utc.is_some());
        let handlers = site.state.registry.job_handlers();
        let process = handlers.iter().find(|j| j.kind == "media.process").unwrap();
        // Longer than the 20 s for the picture, so that the picture gets its reason.
        assert!((25..=60).contains(&process.timeout.as_secs()));

        let good = site.accepted(&chi, &picture::cover(5)).await;
        let bad = site.accepted(&chi, b"\xFF\xD8\xFF\xE0 no picture").await;
        sqlx::query("insert into platform.jobs (kind, payload) values ('media.orphans', '{}')")
            .execute(site.state.db.pool())
            .await
            .unwrap();
        site.real_worker().await;
        assert_eq!(site.look(&chi, &good).await.json()["state"], "ready");
        assert_eq!(site.look(&chi, &bad).await.json()["state"], "failed");
        let tries: Vec<(i32, bool)> = sqlx::query_as(
            "select attempts, dead_at is null and finished_at is not null
             from platform.jobs where kind like 'media.%'",
        )
        .fetch_all(site.state.db.pool())
        .await
        .unwrap();
        assert_eq!(tries, [(1, true); 3], "each job runs once and ends well");
        // The real handler has told the subscribers.
        let mut events = site.events().await;
        events.sort_by_key(|event| event["state"].to_string());
        #[rustfmt::skip]
        let wanted = [
            json!({"mediaId": bad, "ownerId": chi.id, "state": "failed"}),
            json!({"mediaId": good, "ownerId": chi.id, "state": "ready"}),
        ];
        assert_eq!(events, wanted);
    }
}
