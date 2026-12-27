//! Acceptance tests for MD-01, part `process`: how much memory a cover may take. One test in
//! a binary of its own, because the memory is that of the whole process.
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

mod cover {
    use std::fs;
    use std::time::{Duration, Instant};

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
