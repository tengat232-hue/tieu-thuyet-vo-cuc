//! Acceptance tests for MD-01: how many bytes a day. A test binary of its own, because the
//! limit for everybody together counts within one process.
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
    use axum::body::Body;

    use super::site::*;

    /// Sends the start of a GIF and says that it has this length. The length counts, so the
    /// test need not send 200 MB. True if the quota let it in.
    async fn let_in(site: &Site, person: &Person, length: usize) -> bool {
        let answer = site
            .send(upload(person, length, &sha(b"GIF89a"), Body::from("GIF89a")))
            .await;
        if answer.status == 422 {
            return true;
        }
        answer.assert_is(429, "request.rate_limited", "the quota");
        let wait: u64 = answer.header("retry-after").unwrap().parse().unwrap();
        assert!((1..=DAY).contains(&wait), "{wait}");
        false
    }

    #[tokio::test]
    async fn counts_bytes() {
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

        // Somebody else has 100 MB of their own; together it is 200 MB.
        for number in 0..19 {
            assert!(let_in(&site, &dung, LARGEST).await, "5 MB, number {number}");
        }
        assert!(let_in(&site, &dung, LARGEST - 4_096).await);
        assert!(!let_in(&site, &mai, 64 * 1024).await, "more than 200 MB");

        // It comes back evenly: 1 MB in 864 s for one account, in 432 s for all.
        let mb = 1024 * 1024;
        site.pass(420);
        assert!(!let_in(&site, &mai, mb).await, "after 420 s");
        site.pass(20);
        assert!(let_in(&site, &mai, mb).await, "after 440 s");
        site.pass(420);
        assert!(!let_in(&site, &chi, mb).await, "after 860 s");
        site.pass(20);
        assert!(let_in(&site, &chi, mb).await, "after 880 s");
        site.pass(DAY);
        for number in 0..19 {
            assert!(let_in(&site, &chi, LARGEST).await, "the next day, {number}");
        }
        assert!(site.stored().await.2.is_empty(), "nothing was stored");
    }
}
