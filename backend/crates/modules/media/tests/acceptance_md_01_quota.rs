//! Acceptance tests for MD-01: how many bytes one person may send in a day and may have in
//! all. A test binary of its own, because the settings are cached for the whole process.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/md01_app.rs"]
mod app;
#[path = "support/md01_site.rs"]
mod site;

mod quota {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::body::{Body, Bytes};
    use governance::api::{SettingKey, set_setting};
    use serde_json::json;
    use sqlx::types::Uuid;
    use tokio::sync::{Barrier, Mutex};

    use super::site::*;

    const MB: usize = 1024 * 1024;
    /// One after the other: the last test changes the settings.
    static TURN: Mutex<()> = Mutex::const_new(());

    /// Says that it sends a picture of this length, and sends the start of a GIF. The length
    /// counts for the day, so the test need not send 100 MB. Status 422 if it was let in.
    async fn claim(site: &Site, person: &Person, length: usize) -> Answer {
        let hash = sha(b"GIF89a");
        let request = upload(person, length, &hash, Body::from("GIF89a"));
        site.send(request).await
    }

    async fn let_in(site: &Site, person: &Person, length: usize) -> bool {
        let answer = claim(site, person, length).await;
        if answer.status == 422 {
            return true;
        }
        answer.assert_is(429, "request.rate_limited", "the day");
        let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
        assert!((1..=DAY).contains(&wait), "{wait}");
        false
    }

    #[tokio::test]
    async fn counts_bytes() {
        let _turn = TURN.lock().await;
        let site = Site::new().await;
        let (chi, dung, mai) = (author(), author(), author());

        // 150 small ones are no problem: bytes count, not files.
        for number in 0..150 {
            assert!(let_in(&site, &chi, 10).await, "small file {number}");
        }
        // 100 MB in one day and no more; 4 KB are left for rounding.
        for number in 0..19 {
            assert!(let_in(&site, &chi, LARGEST).await, "5 MB, number {number}");
        }
        assert!(!let_in(&site, &chi, LARGEST).await, "more than 100 MB");
        assert!(let_in(&site, &chi, LARGEST - 1_500 - 4_096).await);
        let refused = upload(&chi, 8_192, &sha(b"x"), untouchable());
        let answer = site.send(refused).await;
        answer.assert_is(429, "request.rate_limited", "the body is not read");
        // 8,192 bytes, of which at most 4,096 are free: 3.4 to 7 seconds.
        let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
        assert!((3..=7).contains(&wait), "{wait}");

        // Everybody has a day of their own: nobody can stop the uploads of the site.
        for person in [&dung, &mai] {
            for number in 0..19 {
                assert!(let_in(&site, person, LARGEST).await, "5 MB, {number}");
            }
        }

        // It comes back evenly: 1 MB in 864 s.
        site.pass(850);
        assert!(!let_in(&site, &chi, MB).await, "after 850 s");
        site.pass(30);
        assert!(let_in(&site, &chi, MB).await, "after 880 s");
        site.pass(DAY);
        for number in 0..19 {
            assert!(let_in(&site, &chi, LARGEST).await, "the next day, {number}");
        }
        assert!(site.stored().await.2.is_empty(), "nothing was stored");
    }

    /// A row of this person as if they had sent it `days` ago.
    async fn has(site: &Site, person: &Person, state: &str, bytes: usize, days: u64) -> Uuid {
        let id = Uuid::now_v7();
        let hash = format!("{:064x}", id.as_u128());
        let then = site.state.clock.now().as_offset() - Duration::from_secs(days * DAY);
        sqlx::query(
            "insert into media.media (id, owner_id, purpose, state, sha256, original_key, bytes,
                                      created_at, updated_at)
             values ($1, $2, 'cover', $3, decode($4, 'hex'), 'orig/' || $4, $5, $6, $6)",
        )
        .bind(id)
        .bind(person.id.as_uuid())
        .bind(state)
        .bind(hash)
        .bind(i64::try_from(bytes).unwrap())
        .bind(then)
        .execute(site.state.db.pool())
        .await
        .expect("a row");
        id
    }

    async fn run(site: &Site, sql: &str, id: Uuid) {
        let done = sqlx::query(sql)
            .bind(id)
            .execute(site.state.db.pool())
            .await;
        assert_eq!(done.expect(sql).rows_affected(), 1, "{sql}");
    }

    /// Only the way into the store is the question here.
    fn file(seed: u8) -> Vec<u8> {
        [&[0xFF, 0xD8, 0xFF, 0xE0][..], &[seed; 3_000]].concat()
    }

    #[track_caller]
    fn assert_full(answer: &Answer, name: &str) {
        answer.assert_is(409, "media.quota_full", name);
    }

    #[tokio::test]
    async fn total_of_one_person() {
        let _turn = TURN.lock().await;
        let site = Site::new().await;
        let (chi, dung) = (author(), author());
        let size = file(0).len();

        // Exactly 200 MB are allowed, one byte more is not, and the body is not read.
        let old = has(&site, &chi, "ready", 200 * MB - size, 8).await;
        site.accepted(&chi, &file(1)).await;
        let before = site.stored().await;
        let one_more = upload(&chi, 1, &sha(b"x"), untouchable());
        assert_full(&site.send(one_more).await, "one byte more");
        assert_full(&site.offer(&chi, &file(1)).await, "the same once more");
        assert_eq!(site.stored().await, before, "something was stored");
        // Only their own pictures count.
        site.accepted(&dung, &file(1)).await;

        // The clean-up takes the old one, and there is room again.
        site.clean_up().await;
        site.accepted(&chi, &file(2)).await;
        run_none(&site, old).await;

        // Every picture with a file counts, whatever its state.
        for state in ["uploading", "uploaded", "processing", "ready", "failed"] {
            let person = author();
            let id = has(&site, &person, state, 200 * MB, 0).await;
            assert_full(&claim(&site, &person, size).await, state);
            if state == "failed" {
                let gone = "update media.media set original_key = null where id = $1";
                run(&site, gone, id).await;
                site.accepted(&person, &file(3)).await;
            }
        }

        // Who is refused because of the total has used nothing of the day.
        let mai = author();
        let id = has(&site, &mai, "ready", 200 * MB, 0).await;
        for _ in 0..30 {
            assert_full(&claim(&site, &mai, LARGEST).await, "full");
        }
        run(&site, "delete from media.media where id = $1", id).await;
        for number in 0..19 {
            assert!(let_in(&site, &mai, LARGEST).await, "5 MB, number {number}");
        }
    }

    async fn run_none(site: &Site, id: Uuid) {
        let left: i64 = sqlx::query_scalar("select count(*) from media.media where id = $1")
            .bind(id)
            .fetch_one(site.state.db.pool())
            .await
            .expect("count");
        assert_eq!(left, 0, "the clean-up has taken the old picture");
    }

    /// Two pictures at the same moment, and room for one of them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_for_the_last_place() {
        let _turn = TURN.lock().await;
        let site = Site::new().await;
        let size = file(0).len();
        for round in 0..50_u8 {
            let person = author();
            has(&site, &person, "ready", 200 * MB - size, 0).await;
            let rows = site.rows().await;
            let barrier = Arc::new(Barrier::new(2));
            let both = [round, 255 - round].map(|seed| {
                let (picture, barrier) = (file(seed), barrier.clone());
                let hash = sha(&picture);
                // Both are past the first check when the bytes come. If the second one is
                // refused before that, the first one goes on alone.
                let bytes = futures::stream::once(async move {
                    let both = barrier.wait();
                    let _ = tokio::time::timeout(Duration::from_millis(200), both).await;
                    Ok::<_, axum::Error>(Bytes::from(picture))
                });
                let request = upload(&person, size, &hash, Body::from_stream(bytes));
                tokio::spawn(send(site.router.clone(), request))
            });
            let mut seen = Vec::new();
            for one in both {
                seen.push(one.await.expect("the request").seen());
            }
            seen.sort();
            let wanted = [(202, String::new()), (409, "media.quota_full".to_owned())];
            assert_eq!(seen, wanted, "round {round}");
            assert_eq!(site.rows().await, rows + 1, "round {round}");
            assert_eq!(site.shelf.everything().await.len(), usize::from(round) + 1);
        }
    }

    #[tokio::test]
    async fn settings_decide() {
        let _turn = TURN.lock().await;
        let site = Site::new().await;
        let mut conn = site.state.db.pool().acquire().await.unwrap();
        #[rustfmt::skip]
        let settings = [
            (SettingKey::LimitsCoverBytesMax, MB, 5 * MB),
            (SettingKey::LimitsUploadDayBytesMax, 3 * MB, 100 * MB),
            (SettingKey::LimitsUploadTotalBytesMax, 2 * MB, 200 * MB),
        ];
        for (key, small, _) in settings {
            let done = set_setting(&mut conn, key, &json!(small), None).await;
            done.expect("a smaller limit");
        }
        let (chi, dung) = (author(), author());
        let large = upload(&chi, MB + 1, &sha(b"x"), untouchable());
        let answer = site.send(large).await;
        answer.assert_is(413, "media.too_large", "one picture");
        for _ in 0..2 {
            assert!(let_in(&site, &chi, MB).await, "within the day");
        }
        assert!(let_in(&site, &chi, MB - 4_096).await, "within the day");
        assert!(!let_in(&site, &chi, 8_192).await, "more than the day");
        has(&site, &dung, "ready", MB, 0).await;
        assert!(let_in(&site, &dung, MB).await, "within the total");
        has(&site, &dung, "ready", 1, 0).await;
        assert_full(&claim(&site, &dung, MB).await, "more than the total");
        for (key, _, usual) in settings {
            let done = set_setting(&mut conn, key, &json!(usual), None).await;
            done.expect("the usual limit");
        }
    }
}
