//! Acceptance tests for MD-01 in the real application: the picture's way from the browser to
//! the reader, and what the layers of PL-02 do for it.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/md01_server.rs"]
mod app;
#[path = "support/md01_picture.rs"]
mod picture;
#[path = "support/md01_site.rs"]
mod site;

mod wiring {
    use std::time::Duration;

    use axum::body::{Body, Bytes, to_bytes};
    use platform::jobs::{WorkerOptions, run_worker_with_ports};
    use serde_json::Value;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;
    use tower::ServiceExt;

    use super::picture::cover;
    use super::site::*;

    #[tokio::test]
    async fn from_the_browser_to_the_reader() {
        let site = Site::new().await;
        let chi = author();
        let file = cover(60);
        let large = upload(&chi, LARGEST + 1, &sha(&file), Body::from(file.clone()));
        let answer = site.send(large).await;
        answer.assert_is(413, "server.body_too_large", "PL-02 is first");
        assert_eq!(site.stored().await, (0, 0, Vec::new()));

        let id = site.accepted(&chi, &file).await;
        let stop = CancellationToken::new();
        let options = WorkerOptions {
            concurrency: 1,
            poll_interval: Duration::from_millis(20),
            lock_for: Duration::from_secs(60),
        };
        let worker = tokio::spawn(run_worker_with_ports(
            site.state.db.clone(),
            site.state.ports.clone(),
            site.state.registry.job_handlers(),
            options,
            stop.clone(),
        ));
        soon("the job", async {
            // pack-lint: allow-sleep asks the database until the job is done
            while !site.waiting().await.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        stop.cancel();
        soon("the end of the worker", worker).await.unwrap();

        let answer = site.look(&chi, &id).await;
        assert_eq!(answer.header("cache-control"), Some("private, no-store"));
        let picture = answer.json();
        // The reader has no cookies, and the layers of the API leave the headers alone.
        for size in ["s", "m", "l", "og"] {
            let request = axum::http::Request::builder()
                .uri(url(&picture, size))
                .header("accept-encoding", "gzip, br")
                .body(Body::empty())
                .unwrap();
            let answer = site.send(request).await;
            assert_eq!(answer.status, 200, "{size}");
            assert_eq!(answer.bytes, site.size(&picture, size).await, "{size}");
            #[rustfmt::skip]
            let headers = [
                ("content-type", Some("image/webp")),
                ("cache-control", Some("public, max-age=31536000, immutable")),
                ("x-content-type-options", Some("nosniff")),
                ("content-security-policy", Some("default-src 'none'; sandbox")),
                ("content-encoding", None),
                ("set-cookie", None),
            ];
            for (name, value) in headers {
                assert_eq!(answer.header(name), value, "{size}: {name}");
            }
        }
        for path in ["/media/v/x/m.webp", "/media/x"] {
            let answer = site.get(path).await;
            answer.assert_is(404, "media.not_found", path);
        }
        // Outside `/media/` nothing has changed.
        let answer = site.get("/mediax").await;
        answer.assert_is(404, "server.not_found", "another path");
    }

    /// One byte in a second. The time of tokio stands still while something runs.
    #[tokio::test]
    async fn slow_client_is_cut_off() {
        let site = Site::new().await;
        let chi = author();
        let clean = site.stored().await;
        let bytes = futures::stream::unfold(0_usize, |sent| async move {
            // pack-lint: allow-sleep the slow client itself, in the time of tokio
            tokio::time::sleep(Duration::from_secs(1)).await;
            let byte = [0xFF, 0xD8, 0xFF, 0xE0].get(sent).copied().unwrap_or(0);
            let part: Result<Bytes, axum::Error> = Ok(Bytes::from(vec![byte]));
            Some((part, sent + 1))
        });
        let request = upload(&chi, 1_000, &"ab".repeat(32), Body::from_stream(bytes));
        tokio::time::pause();
        let begin = Instant::now();
        let answer = site.router.clone().oneshot(request).await.unwrap();
        let taken = begin.elapsed();
        tokio::time::resume();
        let status = answer.status().as_u16();
        let body = to_bytes(answer.into_body(), 65_536).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status, 503, "{body}");
        assert_eq!(body["error"]["code"], "server.timeout", "{body}");
        let (least, most) = (Duration::from_millis(29_500), Duration::from_millis(30_500));
        assert!((least..=most).contains(&taken), "{taken:?}");
        assert_eq!(site.stored().await, clean, "something was stored");
        // The same person can send at once again.
        site.accepted(&chi, &cover(61)).await;
    }
}
