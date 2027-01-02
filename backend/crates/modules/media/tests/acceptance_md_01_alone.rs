//! Acceptance tests for MD-01 that share something with the whole process, so nothing else
//! may run beside them: the memory, the settings (cached for 30 s), and the bytes of the day
//! (one table, which forgets by the clock of whoever sends). One after the other.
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

use tokio::sync::Mutex;

static TURN: Mutex<()> = Mutex::const_new(());

mod cover {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::TURN;
    use super::picture::*;
    use super::site::*;

    const MB: u64 = 1_000_000;

    /// The largest memory of this process since the last [`forget_peak`], in bytes.
    fn peak() -> u64 {
        let status = fs::read_to_string("/proc/self/status").expect("Linux");
        let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
        let kilobytes = line.expect("VmHWM").trim().trim_end_matches(" kB");
        kilobytes.parse::<u64>().expect("a number") * 1_024
    }

    fn forget_peak() {
        fs::write("/proc/self/clear_refs", "5").expect("reset VmHWM");
    }

    /// A JPEG whose head claims to be as large as the format allows.
    fn jpeg_claims_all() -> Vec<u8> {
        let mut file = jpeg(&flat(600, 900, RED));
        let at = file
            .windows(2)
            .position(|m| m == [0xFF, 0xC0])
            .expect("the frame header");
        file[at + 5..at + 9].fill(0xFF);
        file
    }

    #[tokio::test]
    async fn header_limit_before_decode() {
        let _turn = TURN.lock().await;
        let site = Site::new().await;
        let chi = author();
        // The ground is warm: what the first picture needs once does not count.
        let first = site.processed(&chi, &cover(7)).await;
        assert_eq!(first["state"], "ready", "{first}");

        #[rustfmt::skip]
        let refused = [
            ("100,000 × 100,000", png_claims(100_000, 100_000), "too_large"),
            ("6,001 × 4,000", png_claims(6_001, 4_000), "too_large"),
            ("4,000 × 6,001", png_claims(4_000, 6_001), "too_large"),
            ("65,536 × 65,536", png_claims(65_536, 65_536), "too_large"),
            ("24,000,001 × 1", png_claims(24_000_001, 1), "too_large"),
            ("a JPEG of 65,535 × 65,535", jpeg_claims_all(), "too_large"),
            ("6,000 × 4,000, but empty", png_claims(6_000, 4_000), "unreadable"),
            ("599 × 900", png(&flat(599, 900, RED)), "too_small"),
            ("600 × 899", png(&flat(600, 899, RED)), "too_small"),
            ("1 × 1", png(&flat(1, 1, RED)), "too_small"),
        ];
        for (name, file, reason) in refused {
            let id = site.accepted(&chi, &file).await;
            let (_, kind, payload) = site.waiting().await.remove(0);
            forget_peak();
            let (before, begin) = (peak(), Instant::now());
            assert_eq!(site.job(&kind, payload).await, Ok(()), "{name}");
            let (taken, memory) = (begin.elapsed(), peak() - before);
            site.work().await;
            let state = site.look(&chi, &id).await.json();
            assert_eq!(state["state"], "failed", "{name}");
            assert_eq!(state["failure"], reason, "{name}");
            // An empty one of 24 megapixels is allowed to try.
            if reason != "unreadable" {
                assert!(taken < Duration::from_secs(1), "{name}: {taken:?}");
                assert!(memory < 20 * MB, "{name}: {memory} bytes");
            }
            assert_eq!(site.shelf.files_of(&sha(&file)).await.len(), 1, "{name}");
        }

        // Exactly 24 megapixels, also when the picture must be turned.
        let paint = |x: u32, y: u32| [(x / 24) as u8, (y / 16) as u8, 120];
        let file = jpeg(&painted(6_000, 4_000, paint));
        assert!(file.len() < LARGEST);
        for (name, file) in [("turned", jpeg_turned(&file, 6)), ("lying", file)] {
            let id = site.accepted(&chi, &file).await;
            let (_, kind, payload) = site.waiting().await.remove(0);
            forget_peak();
            let before = peak();
            assert_eq!(site.job(&kind, payload).await, Ok(()), "{name}");
            let memory = peak() - before;
            println!("24 megapixels, {name}: {} MB", memory / MB);
            assert!(memory < 200 * MB, "{name}: {memory} bytes");
            site.work().await;
            let state = site.look(&chi, &id).await.json();
            assert_eq!(state["state"], "ready", "{name}: {state}");
            let l = decoded(&site.size(&state, "l").await);
            assert_eq!(l.dimensions(), (640, 960), "{name}");
        }
    }
}

mod quota {
    use std::panic::{AssertUnwindSafe, resume_unwind};
    use std::sync::Arc;
    use std::time::Duration;

    use axum::body::{Body, Bytes};
    use futures::FutureExt;
    use governance::api::{SettingKey, set_setting};
    use serde_json::json;
    use sqlx::types::Uuid;
    use tokio::sync::Barrier;

    use super::TURN;
    use super::site::*;

    const MB: usize = 1024 * 1024;

    /// Says that it sends a picture of this length, and sends the start of a GIF. The length
    /// counts for the day, so the test need not send 100 MB. Status 422 if it was let in.
    async fn claim(site: &Site, person: &Person, length: usize) -> Answer {
        let hash = sha(b"GIF89a");
        let request = upload(person, length, &hash, Body::from("GIF89a"));
        site.send(request).await
    }

    /// The seconds to wait for the day; none if it was let in.
    async fn wait(site: &Site, person: &Person, length: usize) -> Option<u64> {
        let answer = claim(site, person, length).await;
        if answer.status == 422 {
            return None;
        }
        answer.assert_is(429, "request.rate_limited", "the day");
        let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
        assert!((1..=DAY).contains(&wait), "{wait}");
        Some(wait)
    }

    async fn let_in(site: &Site, person: &Person, length: usize) -> bool {
        wait(site, person, length).await.is_none()
    }

    /// Exactly the day and not one byte more. `Retry-After` is the first second that helps.
    #[tokio::test]
    async fn exact_to_the_byte_and_the_second() {
        let _turn = TURN.lock().await;
        let site = Site::new().await;
        let chi = author();
        for number in 0..20 {
            assert!(let_in(&site, &chi, LARGEST).await, "5 MB, number {number}");
        }
        // 5 MB come back in 4,320 s, 8,192 bytes in 6.75 s, one byte in less than 1 ms.
        assert_eq!(wait(&site, &chi, 1).await, Some(1), "one byte more");
        assert_eq!(wait(&site, &chi, LARGEST).await, Some(4_320), "5 MB more");
        assert_eq!(wait(&site, &chi, 8_192).await, Some(7), "8 KB more");
        site.pass(6);
        assert_eq!(wait(&site, &chi, 8_192).await, Some(1), "after 6 s");
        site.pass(1);
        assert_eq!(wait(&site, &chi, 8_192).await, None, "after 7 s");
        // A quarter of a second was left over, so 4,319.75 s are missing.
        assert_eq!(wait(&site, &chi, LARGEST).await, Some(4_320), "5 MB again");
        site.pass(4_319);
        assert_eq!(wait(&site, &chi, LARGEST).await, Some(1), "after 4,319 s");
        site.pass(1);
        assert_eq!(wait(&site, &chi, LARGEST).await, None, "after 4,320 s");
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
        // The usual limits come back in any case: the next test finds them in the cache.
        let done = AssertUnwindSafe(small_limits(&site)).catch_unwind().await;
        for (key, _, usual) in settings {
            let done = set_setting(&mut conn, key, &json!(usual), None).await;
            done.expect("the usual limit");
        }
        if let Err(panic) = done {
            resume_unwind(panic);
        }
    }

    /// One picture 1 MB, the day 3 MB, the total 2 MB.
    async fn small_limits(site: &Site) {
        let (chi, dung) = (author(), author());
        let large = upload(&chi, MB + 1, &sha(b"x"), untouchable());
        let answer = site.send(large).await;
        answer.assert_is(413, "media.too_large", "one picture");
        for _ in 0..2 {
            assert!(let_in(site, &chi, MB).await, "within the day");
        }
        assert!(let_in(site, &chi, MB - 4_096).await, "within the day");
        assert!(!let_in(site, &chi, 8_192).await, "more than the day");
        has(site, &dung, "ready", MB, 0).await;
        assert!(let_in(site, &dung, MB).await, "within the total");
        has(site, &dung, "ready", 1, 0).await;
        assert_full(&claim(site, &dung, MB).await, "more than the total");
    }
}
