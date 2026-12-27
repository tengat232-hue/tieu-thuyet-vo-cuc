//! Acceptance tests for MD-01, job `media.orphans`: the clean-up never takes a picture that
//! somebody uses or is about to use.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/md01_app.rs"]
mod app;
#[path = "support/md01_picture.rs"]
mod picture;
#[path = "support/md01_site.rs"]
mod site;

mod gc {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use kernel::{MediaId, Timestamp, UserId};
    use media::api::{MediaPurpose, OwnerKind, OwnerRef, attach, detach};
    use platform::Db;
    use platform::ports::FakeObjectStore;
    use serde_json::{Value, json};
    use tokio::task::JoinHandle;
    use uuid::Uuid;

    use super::picture::cover;
    use super::site::*;

    const WEEK: u64 = 7 * DAY;

    /// A picture that is ready.
    struct Kept {
        id: String,
        owner: UserId,
        hash: String,
        view: Value,
    }

    /// `attach` has no clock and takes the time of the database, so these tests begin now, at
    /// a whole second.
    async fn today() -> Site {
        let now = Timestamp::now().as_offset().replace_nanosecond(0).unwrap();
        let store = Arc::new(FakeObjectStore::default());
        Site::with(store, Timestamp::from_offset(now)).await
    }

    async fn kept(site: &Site, seed: u8) -> Kept {
        let (person, file) = (author(), cover(seed));
        let view = site.processed(&person, &file).await;
        assert_eq!(view["state"], "ready", "{view}");
        Kept {
            id: view["id"].as_str().unwrap().to_owned(),
            owner: person.id,
            hash: sha(&file),
            view,
        }
    }

    /// As if it had been sent, and used for the last time, so many seconds ago.
    async fn set_age(site: &Site, id: &str, seconds: u64) {
        let then = site.state.clock.now().as_offset() - Duration::from_secs(seconds);
        sqlx::query("update media.media set created_at = $2, updated_at = $2 where id = $1::uuid")
            .bind(Uuid::parse_str(id).unwrap())
            .bind(then)
            .execute(site.state.db.pool())
            .await
            .expect("set the age");
    }

    fn story() -> OwnerRef {
        OwnerRef {
            kind: OwnerKind::Story,
            id: Uuid::now_v7(),
        }
    }

    fn number(id: &str) -> MediaId {
        MediaId::from_uuid(Uuid::parse_str(id).unwrap())
    }

    /// Uses the picture for a story; the code if that is refused.
    async fn using(db: Db, id: String, owner: UserId, to: OwnerRef) -> Result<(), &'static str> {
        let mut tx = db.pool().begin().await.expect("begin");
        let done = attach(&mut tx, number(&id), owner, MediaPurpose::Cover, to).await;
        done.map_err(|e| e.code)?;
        tx.commit().await.expect("commit");
        Ok(())
    }

    async fn is_used(site: &Site, kept: &Kept, to: OwnerRef) -> Result<(), &'static str> {
        let done = using(site.state.db.clone(), kept.id.clone(), kept.owner, to);
        soon("attach", done).await
    }

    /// All sizes are served, and the original and the row are there.
    async fn assert_whole(site: &Site, kept: &Kept, name: &str) {
        for size in ["s", "m", "l", "og"] {
            let answer = site.get(&url(&kept.view, size)).await;
            assert_eq!(answer.status, 200, "{name}: {size}");
        }
        assert_eq!(site.shelf.files_of(&kept.hash).await.len(), 5, "{name}");
        assert!(row_exists(site, kept).await, "{name}: the row");
    }

    async fn assert_gone(site: &Site, kept: &Kept, name: &str) {
        let answer = site.get(&url(&kept.view, "l")).await;
        answer.assert_is(404, "media.not_found", name);
        assert!(site.shelf.files_of(&kept.hash).await.is_empty(), "{name}");
        assert!(!row_exists(site, kept).await, "{name}: the row");
    }

    async fn row_exists(site: &Site, kept: &Kept) -> bool {
        sqlx::query_scalar("select exists (select 1 from media.media where id = $1)")
            .bind(number(&kept.id).as_uuid())
            .fetch_one(site.state.db.pool())
            .await
            .expect("the row")
    }

    fn in_background(site: &Site) -> JoinHandle<bool> {
        let work = site.begin("media.orphans", json!({}));
        tokio::spawn(async move { work.await.is_ok() })
    }

    #[tokio::test]
    async fn never_collects_referenced_or_recent() {
        let site = today().await;
        // Used, and as old as can be.
        let used = kept(&site, 20).await;
        is_used(&site, &used, story()).await.expect("attach");
        set_age(&site, &used.id, 1_000 * DAY).await;
        // Not used: just under, exactly, and just over 7 days.
        let young = kept(&site, 21).await;
        set_age(&site, &young.id, WEEK - HOUR).await;
        let exact = kept(&site, 22).await;
        set_age(&site, &exact.id, WEEK).await;
        let old = kept(&site, 23).await;
        set_age(&site, &old.id, WEEK + 1).await;
        // The same picture of two people: one uses it.
        let twin_used = kept(&site, 24).await;
        let twin_free = kept(&site, 24).await;
        is_used(&site, &twin_used, story()).await.expect("attach");
        set_age(&site, &twin_used.id, 30 * DAY).await;
        set_age(&site, &twin_free.id, 30 * DAY).await;
        // The same picture sent twice: once long ago, once just now.
        let sent_old = kept(&site, 25).await;
        let sent_now = kept(&site, 25).await;
        set_age(&site, &sent_old.id, 30 * DAY).await;
        // Sent long ago, tried for a story a moment ago, and taken off again.
        let tried = kept(&site, 26).await;
        set_age(&site, &tried.id, 30 * DAY).await;
        let to = story();
        is_used(&site, &tried, to.clone()).await.expect("attach");
        let mut conn = site.state.db.pool().acquire().await.unwrap();
        detach(&mut conn, number(&tried.id), to)
            .await
            .expect("detach");
        drop(conn);
        // One that failed is an orphan like others.
        let broken = b"\xFF\xD8\xFF\xE0 no picture";
        let failed = site.accepted(&author(), broken).await;
        site.work().await;
        set_age(&site, &failed, WEEK + 1).await;

        let stay = [
            (&used, "used"),
            (&young, "6 days and 23 hours"),
            (&exact, "exactly 7 days"),
            (&twin_used, "one of two uses it"),
            (&twin_free, "the other of the two"),
            (&sent_old, "sent again: the old row"),
            (&sent_now, "sent again: the new row"),
            (&tried, "attached a moment ago"),
        ];
        for (kept, name) in stay {
            assert_whole(&site, kept, name).await;
        }
        assert_whole(&site, &old, "7 days and a second, before").await;
        for run in ["the first run", "the second run"] {
            site.clean_up().await;
            for (kept, name) in stay {
                assert_whole(&site, kept, &format!("{name}, {run}")).await;
            }
            assert_gone(&site, &old, run).await;
            assert!(site.shelf.files_of(&sha(broken)).await.is_empty(), "{run}");
            assert_eq!(site.rows().await, 8, "{run}");
        }

        // A day later only what is used, or was used within 7 days, is still there.
        site.pass(DAY);
        site.clean_up().await;
        assert_gone(&site, &young, "a day later").await;
        assert_gone(&site, &exact, "a day later").await;
        assert_whole(&site, &tried, "a day later").await;
        site.pass(WEEK);
        site.clean_up().await;
        for (kept, name) in [(&sent_old, "old"), (&sent_now, "new"), (&tried, "tried")] {
            assert_gone(&site, kept, name).await;
        }
        for (kept, name) in [(&used, "used"), (&twin_used, "twin"), (&twin_free, "twin")] {
            assert_whole(&site, kept, name).await;
        }
        // What is gone can be sent again.
        let again = kept(&site, 23).await;
        assert_whole(&site, &again, "sent again").await;
    }

    /// The job stands before its first delete. Whoever attaches one of the other pictures in
    /// this moment keeps it. The one that is being deleted is refused, or it stays whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn attached_during_the_run() {
        let site = today().await;
        let mut orphans = Vec::new();
        for seed in 30..33 {
            let kept = kept(&site, seed).await;
            set_age(&site, &kept.id, 30 * DAY).await;
            orphans.push(kept);
        }
        let gate = site.shelf.gate("delete");
        let run = in_background(&site);
        let key = gate.reached().await;
        let taken = orphans.iter().position(|o| key.contains(&o.hash));
        let taken = orphans.remove(taken.expect("one of the three"));
        for other in &orphans {
            is_used(&site, other, story()).await.expect("attach");
        }
        let db = site.state.db.clone();
        let late = tokio::spawn(using(db, taken.id.clone(), taken.owner, story()));
        gate.open();
        assert!(soon("the clean-up", run).await.unwrap(), "the job");
        let late = soon("the late attach", late).await.unwrap();
        for other in &orphans {
            assert_whole(&site, other, "attached during the run").await;
        }
        match late {
            Ok(()) => assert_whole(&site, &taken, "attached at the last moment").await,
            Err(code) => {
                let known = ["media.not_found", "media.not_ready"];
                assert!(known.contains(&code), "{code}");
                assert_gone(&site, &taken, "refused, so it is gone").await;
            }
        }
        site.clean_up().await;
        for other in &orphans {
            assert_whole(&site, other, "the next run").await;
        }
    }

    /// The same picture comes in again while its old file is being deleted: whoever gets a
    /// 202 has a picture.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sent_again_during_the_run() {
        let site = today().await;
        let old = kept(&site, 40).await;
        set_age(&site, &old.id, 30 * DAY).await;
        let gate = site.shelf.gate("delete");
        let run = in_background(&site);
        gate.reached().await;
        let (person, file) = (author(), cover(40));
        let request = upload(&person, file.len(), &sha(&file), file.clone().into());
        let mut sent = tokio::spawn(send(site.router.clone(), request));
        // It may be ready before the delete goes on, or wait for it. Both are good; half a
        // second lets a fast one through.
        let early = tokio::time::timeout(Duration::from_millis(500), &mut sent).await;
        gate.open();
        assert!(soon("the clean-up", run).await.unwrap(), "the job");
        let answer = match early {
            Ok(answer) => answer,
            Err(_) => soon("the upload", sent).await,
        };
        let answer = answer.unwrap();
        answer.assert_is(202, "", "the same picture again");
        site.work().await;
        let id = answer.json()["id"].as_str().unwrap().to_owned();
        let view = site.look(&person, &id).await.json();
        assert_eq!(view["state"], "ready", "{view}");
        let new = Kept {
            id,
            owner: person.id,
            hash: old.hash.clone(),
            view,
        };
        assert_whole(&site, &new, "sent again").await;
    }

    /// The server dies during an upload, before or after the file is written. What it leaves
    /// is gone after a day, and nobody else loses the same picture.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn crashed_upload_does_not_stay() {
        for (seed, call) in [(60, "put"), (61, "after put")] {
            let site = today().await;
            let (chi, file) = (author(), cover(seed));
            let hash = sha(&file);
            let gate = site.shelf.gate(call);
            let request = upload(&chi, file.len(), &hash, file.clone().into());
            let sent = tokio::spawn(send(site.router.clone(), request));
            gate.reached().await;
            sent.abort();
            assert!(sent.await.is_err_and(|e| e.is_cancelled()));
            let left = usize::from(call == "after put");
            assert_eq!(site.shelf.files_of(&hash).await.len(), left, "{call}");
            assert_eq!(states(&site).await, ["uploading"], "{call}");
            assert!(site.waiting().await.is_empty(), "{call}: no job yet");
            if seed == 61 {
                // Exactly a day old: an upload that may still go on. A second later: no.
                site.pass(DAY);
                site.clean_up().await;
                assert_eq!(states(&site).await, ["uploading"], "exactly a day");
                assert_eq!(site.shelf.files_of(&hash).await.len(), 1);
                site.pass(1);
                site.clean_up().await;
                assert_eq!(site.stored().await, (0, 0, Vec::new()), "{call}");
                continue;
            }
            // Before that a second person has sent the same picture.
            let twin = kept(&site, seed).await;
            site.pass(DAY + 1);
            site.clean_up().await;
            assert_eq!(states(&site).await, ["ready"], "{call}");
            assert_whole(&site, &twin, "of somebody else").await;
        }
    }

    async fn states(site: &Site) -> Vec<String> {
        sqlx::query_scalar("select state from media.media order by created_at, id")
            .fetch_all(site.state.db.pool())
            .await
            .expect("states")
    }

    /// Killed before its first delete, and started again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn killed_and_started_again() {
        let site = today().await;
        let used = kept(&site, 50).await;
        is_used(&site, &used, story()).await.expect("attach");
        set_age(&site, &used.id, 30 * DAY).await;
        let mut orphans = Vec::new();
        for seed in 51..53 {
            let kept = kept(&site, seed).await;
            set_age(&site, &kept.id, 30 * DAY).await;
            orphans.push(kept);
        }
        let gate = site.shelf.gate("delete");
        let run = in_background(&site);
        gate.reached().await;
        run.abort();
        assert!(run.await.is_err_and(|e| e.is_cancelled()));
        // Once more it fails on the way: the disk is gone. The job is tried again later.
        site.shelf.broken.store(true, Ordering::SeqCst);
        assert_eq!(site.job("media.orphans", json!({})).await, Err(true));
        site.shelf.broken.store(false, Ordering::SeqCst);
        site.clean_up().await;
        for orphan in &orphans {
            assert_gone(&site, orphan, "after the second start").await;
        }
        assert_whole(&site, &used, "after the second start").await;
        assert_eq!(site.shelf.everything().await.len(), 5);
        assert_eq!(site.rows().await, 1);
    }
}
