//! Acceptance tests for MD-01, part `process`: what a cover becomes.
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
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use image::RgbImage;
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::picture::*;
    use super::site::*;

    const SIZES: [&str; 4] = ["s", "m", "l", "og"];

    /// White inside this rectangle and black outside, so a cut that is wrong by one pixel
    /// leaves a black edge.
    fn window(width: u32, height: u32, (x, y, w, h): (u32, u32, u32, u32)) -> RgbImage {
        painted(width, height, |px, py| {
            if (x..x + w).contains(&px) && (y..y + h).contains(&py) {
                WHITE
            } else {
                BLACK
            }
        })
    }

    async fn assert_no_traces(site: &Site, picture: &Value, name: &str) {
        for size in SIZES {
            let file = site.size(picture, size).await;
            assert_eq!(webp_parts(&file), ["VP8 "], "{name}: {size}");
            for trace in ["Exif", "EXIF", "ICCP", "XMP ", "xmp", "MD01", "Comment"] {
                assert!(!holds(&file, trace.as_bytes()), "{name}: {trace} in {size}");
            }
        }
    }

    #[tokio::test]
    async fn no_metadata() {
        let site = Site::new().await;
        let chi = author();
        // Stored lying on its side: blue is on the left, and must end at the top.
        let lying = painted(900, 600, |x, _| if x < 450 { BLUE } else { YELLOW });
        let files = [
            ("JPEG", jpeg_with_secrets(&jpeg(&lying), 6), true),
            ("PNG", png_with_secrets(&png(&flat(700, 990, GREEN))), false),
            ("WebP", webp_with_secrets(&webp(&lying), 900, 600, 6), true),
        ];
        for (name, file, turned) in files {
            // The test would prove nothing if the traces were not there.
            assert!(holds(&file, PLACE.as_bytes()) && holds(&file, DESCRIPTION.as_bytes()));
            let picture = site.processed(&chi, &file).await;
            assert_no_traces(&site, &picture, name).await;
            if turned {
                let l = decoded(&site.size(&picture, "l").await);
                assert_eq!(l.dimensions(), (600, 900), "{name}");
                assert_pixel(&l, 300, 20, BLUE, name);
                assert_pixel(&l, 300, 430, BLUE, name);
                assert_pixel(&l, 300, 470, YELLOW, name);
                assert_pixel(&l, 300, 880, YELLOW, name);
            }
            // Only the original has them, and nobody gets its address.
            let text = picture.to_string();
            assert!(!text.contains("orig"), "{name}: {text}");
        }
    }

    /// A picture whose dominant colour comes from the clear half, not from the mean, and not
    /// from a smaller copy, in which the noise has become one brown.
    #[tokio::test]
    async fn dominant_not_average() {
        let site = Site::new().await;
        let chi = author();
        let mut seed = 0x2027_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            u8::try_from((seed >> 16) % 120).unwrap()
        };
        let mut brown = flat(600, 900, RED);
        for (_, y, pixel) in brown.enumerate_pixels_mut() {
            if y >= 400 {
                pixel.0 = [60 + noise(), 30 + noise(), noise()];
            }
        }
        // White and black are not looked at, although there is more of them.
        let paper = painted(600, 900, |_, y| match y {
            0..350 => WHITE,
            350..700 => BLACK,
            _ => GREEN,
        });
        // Two shades in one cell of 16 × 16 × 16: the mean of its pixels.
        let shade = |x: u32| if x % 2 == 0 { 162 } else { 172 };
        let shades = painted(600, 900, |x, _| [shade(x), 34, 50]);
        // What is cut off does not count: 1,400 wide, 600 of them stay.
        let cut = painted(1_400, 900, |x, _| {
            if (400..1_000).contains(&x) {
                BLUE
            } else {
                RED
            }
        });
        // Only white: then white it is.
        let files = [
            ("noise", png(&brown), css(RED)),
            ("paper", png(&paper), css(GREEN)),
            ("shades", png(&shades), css([167, 34, 50])),
            ("cut", png(&cut), css(BLUE)),
            ("white", png(&flat(600, 900, WHITE)), css(WHITE)),
            // At the edge of nearly white and nearly black: the cells 15 and 0.
            ("240", png(&half([240, 240, 240])), css(RED)),
            ("239", png(&half([239, 240, 240])), css([239, 240, 240])),
            ("15", png(&half([15, 15, 15])), css(RED)),
            ("16", png(&half([16, 15, 15])), css([16, 15, 15])),
        ];
        for (name, file, colour) in files {
            let picture = site.processed(&chi, &file).await;
            let seen = &picture["variants"]["dominantColor"];
            assert_eq!(seen, &json!(colour), "{name}");
        }
    }

    /// A little more than half of this colour, the rest red.
    fn half(colour: [u8; 3]) -> RgbImage {
        painted(600, 900, |_, y| if y < 500 { colour } else { RED })
    }

    #[tokio::test]
    async fn turned_by_orientation() {
        let site = Site::new().await;
        let chi = author();
        // Top left, top right, bottom right, bottom left of the stored picture, and where
        // each of them must be seen (EXIF 2.32, tag 0x0112).
        let [a, b, c, d] = [RED, GREEN, BLUE, YELLOW];
        #[rustfmt::skip]
        let table = [
            (1, [a, b, c, d]), (2, [b, a, d, c]), (3, [c, d, a, b]), (4, [d, c, b, a]),
            (5, [a, d, c, b]), (6, [d, a, b, c]), (7, [c, b, a, d]), (8, [b, c, d, a]),
        ];
        for (orientation, [tl, tr, br, bl]) in table {
            let (width, height) = if orientation < 5 {
                (600, 900)
            } else {
                (900, 600)
            };
            let (half_width, half_height) = (width / 2, height / 2);
            let stored = painted(width, height, |x, y| match (x < half_width, y < half_height) {
                (true, true) => a,
                (false, true) => b,
                (false, false) => c,
                (true, false) => d,
            });
            let name = format!("orientation {orientation}");
            let file = jpeg_turned(&jpeg(&stored), orientation);
            let picture = site.processed(&chi, &file).await;
            let l = decoded(&site.size(&picture, "l").await);
            assert_eq!(l.dimensions(), (600, 900), "{name}");
            #[rustfmt::skip]
            let corners = [(150, 225, tl), (450, 225, tr), (450, 675, br), (150, 675, bl)];
            for (x, y, wanted) in corners {
                assert_pixel(&l, x, y, wanted, &name);
            }
        }
        // The size counts after the turn.
        let lying = jpeg_turned(&jpeg(&flat(600, 900, RED)), 6);
        let picture = site.processed(&chi, &lying).await;
        assert_eq!(picture["failure"], "too_small", "900 × 600 after the turn");
        // A wrong orientation is no orientation.
        let odd = jpeg_turned(&jpeg(&flat(600, 900, RED)), 9);
        assert_eq!(site.processed(&chi, &odd).await["state"], "ready");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1_000))]
        #[test]
        fn crop_area_is_maximal(width in 600_u32..6_000, height in 900_u32..9_000) {
            let (x, y, w, h) = media::api::testing::crop(width, height);
            // The largest 2:3 part, found by the side that limits it, with real numbers.
            let scale = (f64::from(width) / 2.0).min(f64::from(height) / 3.0);
            prop_assert_eq!(w, (scale * 2.0 + 1e-6).floor() as u32);
            prop_assert_eq!(h, (scale * 3.0 + 1e-6).floor() as u32);
            // Centred, but of what is too high 30% goes at the top.
            prop_assert_eq!(x, (width - w) / 2);
            let too_high = f64::from(height - h);
            prop_assert_eq!(y, (too_high * 0.3 + 1e-6).floor() as u32);
        }
    }

    #[tokio::test]
    async fn never_enlarged() {
        let site = Site::new().await;
        let chi = author();
        // Size of the picture, what is cut out of it, and the largest size made of it.
        #[rustfmt::skip]
        let table = [
            ((600, 900), (0, 0, 600, 900), (600, 900)),
            ((601, 900), (0, 0, 600, 900), (600, 900)),
            ((600, 2_000), (0, 330, 600, 900), (600, 900)),
            ((2_001, 900), (700, 0, 600, 900), (600, 900)),
            ((639, 959), (0, 0, 639, 958), (639, 958)),
            ((640, 960), (0, 0, 640, 960), (640, 960)),
            ((641, 962), (0, 0, 641, 961), (640, 960)),
            ((1_000, 1_000), (167, 0, 666, 1_000), (640, 960)),
        ];
        for ((width, height), cut, largest) in table {
            let name = format!("{width} × {height}");
            let crop = media::api::testing::crop(width, height);
            assert_eq!(crop, cut, "{name}");
            let file = png(&window(width, height, cut));
            let picture = site.processed(&chi, &file).await;
            for (size, wanted) in [("s", (160, 240)), ("m", (320, 480)), ("l", largest)] {
                let made = decoded(&site.size(&picture, size).await);
                assert_eq!(made.dimensions(), wanted, "{name}: {size}");
                for (x, y, pixel) in made.enumerate_pixels() {
                    let light = pixel.0.iter().all(|c| *c >= 200);
                    assert!(light, "{name}: {size} has {pixel:?} at {x}, {y}");
                }
            }
            let og = decoded(&site.size(&picture, "og").await);
            assert_eq!(og.dimensions(), (1_200, 630), "{name}: og");
        }
    }

    /// The picture for shared links: the whole cover, 420 × 630 in the middle, on its
    /// dominant colour.
    #[tokio::test]
    async fn picture_for_links() {
        let site = Site::new().await;
        let chi = author();
        let file = png(&painted(800, 1_200, |_, y| if y < 480 { BLUE } else { RED }));
        let picture = site.processed(&chi, &file).await;
        assert_eq!(picture["variants"]["dominantColor"], css(RED));
        let og = decoded(&site.size(&picture, "og").await);
        #[rustfmt::skip]
        let table = [
            (5, 5, RED), (1_194, 5, RED), (5, 624, RED), (382, 100, RED), (817, 100, RED),
            (398, 5, BLUE), (802, 5, BLUE), (600, 5, BLUE), (600, 240, BLUE), (600, 264, RED),
            (600, 624, RED),
        ];
        for (x, y, wanted) in table {
            assert_pixel(&og, x, y, wanted, "og");
        }

        // What is transparent lies on white, not on black.
        let mut half = image::RgbaImage::from_pixel(600, 900, image::Rgba([20, 40, 200, 255]));
        for (_, y, pixel) in half.enumerate_pixels_mut() {
            if y < 400 {
                pixel.0 = [0, 0, 0, 0];
            }
        }
        let mut file = std::io::Cursor::new(Vec::new());
        half.write_to(&mut file, image::ImageFormat::Png).unwrap();
        let picture = site.processed(&chi, file.get_ref()).await;
        let l = decoded(&site.size(&picture, "l").await);
        assert_pixel(&l, 300, 200, WHITE, "transparent");
        assert_pixel(&l, 300, 600, BLUE, "not transparent");
        assert_eq!(picture["variants"]["dominantColor"], css(BLUE));
    }

    /// Broken files end as `failed` with a reason, and that is the end: no second try.
    #[tokio::test]
    async fn failed_is_final() {
        let site = Site::new().await;
        let chi = author();
        let good = painted(600, 900, |x, y| [(x % 200) as u8, (y % 200) as u8, 90]);
        let (png, jpeg, webp) = (png(&good), jpeg(&good), webp(&good));
        let cut = |file: &[u8], keep: usize| file[..file.len() * keep / 100].to_vec();
        let mut flipped = png.clone();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 0x55;
        let files = [
            ("a PNG cut in the middle", cut(&png, 50), "unreadable"),
            ("a JPEG cut in the middle", cut(&jpeg, 50), "unreadable"),
            ("a JPEG cut near the end", cut(&jpeg, 99), "unreadable"),
            ("a WebP cut in the middle", cut(&webp, 50), "unreadable"),
            ("a PNG with a wrong byte", flipped, "unreadable"),
            ("only the first bytes", png[..8].to_vec(), "unreadable"),
        ];
        for (number, (name, file, reason)) in files.into_iter().enumerate() {
            let id = site.accepted(&chi, &file).await;
            let jobs = site.waiting().await;
            assert_eq!(jobs.len(), 1, "{name}");
            let (_, kind, payload) = jobs[0].clone();
            assert_eq!(kind, "media.process", "{name}");
            // The work of the job is done: a dead job would wake somebody at night.
            site.work().await;
            let state = site.look(&chi, &id).await.json();
            assert_eq!(state["state"], "failed", "{name}");
            assert_eq!(state["failure"], reason, "{name}");
            assert!(state["variants"].is_null(), "{name}");
            assert_eq!(site.shelf.files_of(&sha(&file)).await.len(), 1, "{name}");
            // Even if the job runs again, the picture is not opened again.
            site.shelf.asked();
            assert_eq!(site.job(&kind, payload).await, Ok(()), "{name}");
            assert_eq!(site.shelf.asked(), [""; 0], "{name}: tried again");
            assert_eq!(site.look(&chi, &id).await.json(), state, "{name}");
            let events = site.events().await;
            assert_eq!(events.len(), number + 1, "{name}: one event each");
            let event = json!({"mediaId": id, "ownerId": chi.id, "state": "failed"});
            assert_eq!(events[number], event, "{name}");
        }
    }

    #[tokio::test]
    async fn too_slow_and_no_store() {
        let site = Site::new().await;
        let chi = author();
        let file = png(&painted(2_000, 3_000, |x, y| [x as u8, y as u8, 7]));
        let id = site.accepted(&chi, &file).await;
        let (job, kind, payload) = site.waiting().await.remove(0);

        // Without the store nothing is decided about the picture: later once more.
        site.shelf.broken.store(true, Ordering::SeqCst);
        assert_eq!(site.job(&kind, payload.clone()).await, Err(true));
        site.shelf.broken.store(false, Ordering::SeqCst);
        site.shelf.full.store(true, Ordering::SeqCst);
        assert_eq!(site.job(&kind, payload.clone()).await, Err(true));
        site.shelf.full.store(false, Ordering::SeqCst);
        assert_ne!(site.look(&chi, &id).await.json()["state"], "failed");
        assert!(site.events().await.is_empty());

        // The limit is 20 s; the test gives it 1 ms.
        let limit = Duration::from_millis(1);
        let done = media::api::testing::process_within(&site.state, payload.clone(), limit);
        assert!(soon("the limit", done).await.is_ok());
        let state = site.look(&chi, &id).await.json();
        assert_eq!(state["state"], "failed");
        assert_eq!(state["failure"], "timeout");
        site.job(&kind, payload).await.expect("nothing to do");
        assert_eq!(site.look(&chi, &id).await.json(), state);
        let files = site.shelf.files_of(&sha(&file)).await;
        assert_eq!(files, [format!("orig/{}", sha(&file))], "no variants");
        sqlx::query("delete from platform.jobs where id = $1")
            .bind(job)
            .execute(site.state.db.pool())
            .await
            .unwrap();

        // A good one: the event, and nothing changes when its job runs twice.
        let id = site.accepted(&chi, &cover(4)).await;
        let (_, kind, payload) = site.waiting().await.remove(0);
        site.work().await;
        let state = site.look(&chi, &id).await.json();
        assert_eq!(state["state"], "ready");
        let before = (site.shelf.everything().await, site.events().await);
        let event = json!({"mediaId": id, "ownerId": chi.id, "state": "ready"});
        assert_eq!(before.1.last(), Some(&event));
        assert_eq!(before.1.len(), 2, "one for each picture");
        site.job(&kind, payload).await.expect("once more");
        assert_eq!(site.look(&chi, &id).await.json(), state);
        let after = (site.shelf.everything().await, site.events().await);
        assert_eq!(after, before);
    }
}

mod wiring {
    use std::sync::Arc;
    use std::time::Duration;

    use kernel::Timestamp;
    use platform::jobs::{WorkerOptions, run_worker_with_ports};
    use platform::ports::FakeObjectStore;
    use tokio_util::sync::CancellationToken;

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
        let stop = CancellationToken::new();
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(20),
            lock_for: Duration::from_secs(60),
        };
        let worker = tokio::spawn(run_worker_with_ports(
            site.state.db.clone(),
            site.state.ports.clone(),
            handlers,
            options,
            stop.clone(),
        ));
        soon("the three jobs", async {
            // pack-lint: allow-sleep asks the database until the jobs are done
            while !site.waiting().await.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        stop.cancel();
        soon("the end of the worker", worker).await.unwrap();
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
    }
}
