//! Acceptance tests for MD-01, part `upload`: what is taken from a stranger and what not.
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

mod upload {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use axum::body::{Body, Bytes};
    use futures::StreamExt;
    use sqlx::Row;
    use tokio::sync::{Barrier, Notify};

    use super::picture::{self, BLUE, RED, flat};
    use super::site::*;

    /// Filled with zeros up to this size.
    fn padded(start: &[u8], size: usize) -> Vec<u8> {
        let mut file = start.to_vec();
        file.resize(size, 0);
        file
    }

    #[tokio::test]
    async fn magic_bytes_not_extension() {
        let site = Site::new().await;
        let chi = author();
        let small = flat(600, 900, RED);
        let html = [
            &[0xFF, 0xD8, 0xFF, 0xE0][..],
            b"<html><script>alert(1)</script></html>",
        ]
        .concat();
        let good = [
            ("a JPEG", picture::jpeg(&small), "image/jpeg", "a.jpg"),
            ("a PNG", picture::png(&small), "text/html", "a.svg"),
            ("a WebP", picture::webp(&small), "image/gif", "a"),
            (
                "a JPEG called x.png",
                picture::jpeg(&flat(600, 900, BLUE)),
                "image/png",
                "x.png",
            ),
            ("HTML behind a JPEG start", html, "image/jpeg", "b.jpg"),
        ];
        let mut ids = Vec::new();
        for (name, file, kind, called) in &good {
            let request = from("POST", "/api/v1/media?purpose=cover", Some(&chi))
                .header("content-type", *kind)
                .header("content-disposition", format!("filename=\"{called}\""))
                .header("content-length", file.len())
                .header("x-content-sha256", sha(file))
                .body(Body::from(file.clone()))
                .unwrap();
            let answer = site.send(request).await;
            answer.assert_is(202, "", name);
            let body = answer.json();
            let id = body["id"].as_str().expect("an id").to_owned();
            assert_eq!(body, serde_json::json!({ "id": id }), "{name}");

            let row = sqlx::query(
                "select owner_id = $2 and purpose = 'cover' and bytes = $3 and sha256 = $4
                        and original_key = $5 and created_at = $6 and updated_at = $6
                        and state in ('uploaded', 'processing') as good
                 from media.media where id = $1::uuid",
            )
            .bind(uuid::Uuid::parse_str(&id).expect("a UUID"))
            .bind(chi.id.as_uuid())
            .bind(i64::try_from(file.len()).unwrap())
            .bind(<sha2::Sha256 as sha2::Digest>::digest(file).to_vec())
            .bind(format!("orig/{}", sha(file)))
            .bind(start().as_offset())
            .fetch_one(site.state.db.pool())
            .await
            .expect("the row");
            assert_eq!(row.get::<Option<bool>, _>("good"), Some(true), "{name}");
            let files = site.shelf.everything().await;
            assert_eq!(files[&format!("orig/{}", sha(file))], file, "{name}");
            ids.push(id);
            assert_eq!(site.stored().await.1, ids.len(), "{name}: one job each");
        }

        let before = site.stored().await;
        #[rustfmt::skip]
        let foreign: [(&str, &[u8]); 12] = [
            ("GIF", b"GIF89a\x58\x02\x84\x03"),
            ("SVG", b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            ("PDF", b"%PDF-1.7\n"),
            ("HTML", b"<!doctype html><img src=x>"),
            ("ZIP", b"PK\x03\x04"),
            ("BMP", b"BM\x36\x40\x18\x00"),
            ("sound in a RIFF", b"RIFF\x24\x00\x00\x00WAVEfmt "),
            ("a small riff", b"riff\x24\x00\x00\x00WEBPVP8 "),
            ("WEBP without RIFF", b"\0\0\0\0\0\0\0\0WEBPVP8 "),
            ("a wrong PNG", b"\x89PNG\n\x1a\n\0\0\0\0\0\0\0\0"),
            ("a wrong JPEG", b"\xFF\xD8\x00\xFF\xE0"),
            ("a JPEG after a space", b" \xFF\xD8\xFF\xE0"),
        ];
        for (name, start) in foreign {
            for file in [start.to_vec(), padded(start, 70_000)] {
                let request = from("POST", "/api/v1/media?purpose=cover", Some(&chi))
                    .header("content-type", "image/jpeg")
                    .header("content-disposition", "filename=\"cover.jpg\"")
                    .header("content-length", file.len())
                    .header("x-content-sha256", sha(&file))
                    .body(Body::from(file))
                    .unwrap();
                let answer = site.send(request).await;
                answer.assert_is(422, "media.bad_type", name);
            }
        }
        #[rustfmt::skip]
        let parts: [&[u8]; 3] = [b"\x89PNG\r\n\x1a", b"\xFF\xD8", b"RIFF\x24\0\0\0WEB"];
        for start in parts {
            let answer = site.offer(&chi, start).await;
            answer.assert_is(422, "media.bad_type", "only a part of the first bytes");
        }
        assert_eq!(site.stored().await, before, "something was stored");

        // The first bytes let the HTML in; the decoder ends its way.
        site.work().await;
        for (id, (name, ..)) in ids.iter().zip(&good) {
            let state = site.look(&chi, id).await.json();
            if *name == "HTML behind a JPEG start" {
                assert_eq!(state["state"], "failed", "{name}");
                assert_eq!(state["failure"], "unreadable", "{name}");
            } else {
                assert_eq!(state["state"], "ready", "{name}");
            }
        }
    }

    #[tokio::test]
    async fn refused_and_nothing_stored() {
        let site = Site::new().await;
        let chi = author();
        let file = picture::cover(1);
        let (size, hash) = (file.len(), sha(&file));
        let clean = site.stored().await;
        let whole = || Body::from(file.clone());

        // Who may not send is told so before the body is read.
        for (person, status, code) in [
            (None, 401, "auth.required"),
            (Some(reader()), 403, "auth.forbidden"),
            (Some(unverified()), 403, "auth.verify_email"),
        ] {
            let request = from("POST", "/api/v1/media?purpose=cover", person.as_ref())
                .header("content-length", size)
                .header("x-content-sha256", &hash)
                .body(untouchable())
                .unwrap();
            site.send(request).await.assert_is(status, code, code);
        }

        // What the head says is judged before the body is read.
        #[rustfmt::skip]
        let purposes = ["", "?purpose=", "?purpose=avatar", "?purpose=Cover", "?for=cover"];
        for query in purposes {
            let request = from("POST", &format!("/api/v1/media{query}"), Some(&chi))
                .header("content-length", size)
                .header("x-content-sha256", &hash)
                .body(untouchable())
                .unwrap();
            let answer = site.send(request).await;
            answer.assert_is(422, "media.purpose_invalid", query);
        }
        let too_large = upload(&chi, LARGEST + 1, &hash, untouchable());
        let answer = site.send(too_large).await;
        answer.assert_is(413, "media.too_large", "5 MB and one byte");
        #[rustfmt::skip]
        let heads = [
            ("no length", None, Some(hash.clone())),
            ("length 0", Some("0".to_owned()), Some(hash.clone())),
            ("+ length", Some(format!("+{size}")), Some(hash.clone())),
            ("no hash", Some(size.to_string()), None),
            ("empty hash", Some(size.to_string()), Some(String::new())),
            ("short hash", Some(size.to_string()), Some(hash[1..].to_owned())),
            ("long hash", Some(size.to_string()), Some(format!("{hash}0"))),
            ("large letters", Some(size.to_string()), Some("AB".repeat(32))),
            ("no digits", Some(size.to_string()), Some("0g".repeat(32))),
        ];
        for (name, length, claim) in heads {
            let mut request = from("POST", "/api/v1/media?purpose=cover", Some(&chi));
            if let Some(length) = length {
                request = request.header("content-length", length);
            }
            if let Some(claim) = claim {
                request = request.header("x-content-sha256", claim);
            }
            let answer = site.send(request.body(untouchable()).unwrap()).await;
            answer.assert_is(422, "media.upload_invalid", name);
        }

        // What only the body shows.
        let mut other = file.clone();
        *other.last_mut().unwrap() ^= 1;
        let long = [&file[..], b"x"].concat();
        #[rustfmt::skip]
        let bodies = [
            ("another picture", size, hash.clone(), Body::from(other)),
            ("shorter than it says", size + 1, hash.clone(), whole()),
            ("longer than it says", size, hash.clone(), Body::from(long)),
            ("longer, hash of all", size - 1, hash.clone(), whole()),
            ("no body", size, hash.clone(), Body::empty()),
        ];
        for (name, length, claim, body) in bodies {
            let answer = site.send(upload(&chi, length, &claim, body)).await;
            answer.assert_is(422, "media.upload_invalid", name);
        }
        assert_eq!(site.stored().await, clean, "something was stored");

        // The largest one is taken, and the store may be out of order.
        let largest = padded(&[0xFF, 0xD8, 0xFF, 0xE0], LARGEST);
        site.shelf.broken.store(true, Ordering::SeqCst);
        let answer = site.offer(&chi, &largest).await;
        answer.assert_is(503, "server.not_ready", "no store");
        assert_eq!(site.stored().await, clean, "no store");
        site.shelf.broken.store(false, Ordering::SeqCst);
        site.shelf.full.store(true, Ordering::SeqCst);
        let answer = site.offer(&chi, &largest).await;
        answer.assert_is(503, "media.storage_full", "a full disk");
        assert_eq!(site.stored().await, clean, "a full disk");
        site.shelf.full.store(false, Ordering::SeqCst);
        site.accepted(&chi, &largest).await;
        assert_eq!(site.rows().await, 1);
    }

    #[tokio::test]
    async fn cut_off_and_sent_again() {
        let site = Site::new().await;
        let (chi, dung) = (author(), author());
        let file = Bytes::from(picture::cover(2));
        let (size, hash) = (file.len(), sha(&file));
        let clean = site.stored().await;

        // The line breaks in the middle.
        let half = file.slice(..size / 2);
        let parts: [Result<Bytes, io::Error>; 2] = [
            Ok(half.clone()),
            Err(io::ErrorKind::ConnectionReset.into()),
        ];
        let body = Body::from_stream(futures::stream::iter(parts));
        let answer = site.send(upload(&chi, size, &hash, body)).await;
        answer.assert_is(422, "media.upload_invalid", "a broken line");

        // The browser goes away: the server drops the request.
        let taken = Arc::new(Notify::new());
        let seen = taken.clone();
        let rest = futures::stream::once(async move {
            seen.notify_one();
            std::future::pending::<Result<Bytes, io::Error>>().await
        });
        let body = futures::stream::iter([Ok(half)]).chain(rest);
        let request = upload(&chi, size, &hash, Body::from_stream(body));
        let request = tokio::spawn(send(site.router.clone(), request));
        soon("half of the body", taken.notified()).await;
        request.abort();
        assert!(request.await.is_err_and(|e| e.is_cancelled()));
        assert_eq!(site.stored().await, clean, "half a picture was stored");

        // Again and whole, in small pieces; then twice more, also by somebody else.
        let pieces: Vec<Result<Bytes, io::Error>> = (0..size)
            .step_by(7)
            .map(|at| Ok(file.slice(at..size.min(at + 7))))
            .collect();
        let body = Body::from_stream(futures::stream::iter(pieces));
        let answer = site.send(upload(&chi, size, &hash, body)).await;
        answer.assert_is(202, "", "in small pieces");
        let first = answer.json()["id"].as_str().unwrap().to_owned();
        let second = site.accepted(&chi, &file).await;
        site.work().await;
        let third = site.accepted(&dung, &file).await;
        site.work().await;
        assert!(first != second && second != third && first != third);
        assert_eq!(site.rows().await, 3, "a new row each time");

        let picture = site.look(&chi, &first).await.json();
        assert_eq!(picture["state"], "ready");
        for (person, id) in [(&chi, &second), (&dung, &third)] {
            let same = site.look(person, id).await.json();
            assert_eq!(same["variants"], picture["variants"]);
            assert_eq!(same["state"], "ready");
        }
        let files = site.shelf.everything().await;
        let originals: Vec<_> = files.keys().filter(|k| k.starts_with("orig/")).collect();
        assert_eq!(originals, [&format!("orig/{hash}")], "one stored file");
        assert_eq!(files.len(), 5, "and one of each size: {:?}", files.keys());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_equal_at_the_same_moment() {
        let site = Site::new().await;
        let people = [author(), author()];
        for round in 0..50_u8 {
            // Not a whole picture: only the way into the store is the question here.
            let file = [&[0xFF, 0xD8, 0xFF, 0xE0][..], &[round; 3_000]].concat();
            let barrier = Arc::new(Barrier::new(2));
            let both = people.clone().map(|person| {
                let request = upload(&person, file.len(), &sha(&file), file.clone().into());
                let (router, barrier) = (site.router.clone(), barrier.clone());
                tokio::spawn(async move {
                    barrier.wait().await;
                    send(router, request).await
                })
            });
            let mut ids = Vec::new();
            for one in both {
                let answer = one.await.expect("the request");
                answer.assert_is(202, "", &format!("round {round}"));
                ids.push(answer.json()["id"].as_str().unwrap().to_owned());
            }
            assert_ne!(ids[0], ids[1], "round {round}");
            assert_eq!(site.rows().await, 2 * (i64::from(round) + 1));
            assert_eq!(site.shelf.files_of(&sha(&file)).await.len(), 1);
        }
        assert_eq!(site.shelf.everything().await.len(), 50);
    }

    #[tokio::test]
    async fn state_only_for_its_owner() {
        let site = Site::new().await;
        let (chi, dung) = (author(), author());
        let id = site.accepted(&chi, &picture::cover(3)).await;
        let early = site.look(&chi, &id).await;
        early.assert_is(200, "", "before the work");
        let early = early.json();
        assert_eq!(early["id"], id.as_str());
        assert!(["uploaded", "processing"].contains(&early["state"].as_str().unwrap()));
        assert!(early["variants"].is_null() && early["failure"].is_null());
        site.work().await;
        let ready = site.look(&chi, &id).await.json();
        assert_eq!(ready["state"], "ready");
        assert!(ready["failure"].is_null());
        for name in ["s", "m", "l", "og"] {
            assert!(url(&ready, name).contains(&sha(&picture::cover(3))));
        }

        // Somebody else's picture looks like one that does not exist.
        let unknown = "0194c8a0-0000-7000-8000-000000000001";
        let nothing = site.look(&dung, unknown).await;
        nothing.assert_is(404, "media.not_found", "unknown");
        for (person, id) in [(&dung, id.as_str()), (&chi, unknown), (&chi, "7")] {
            let answer = site.look(person, id).await;
            answer.assert_is(404, "media.not_found", id);
            assert_eq!(answer.bytes, nothing.bytes, "{id}");
        }
        let guest = site.get(&format!("/api/v1/media/{id}")).await;
        guest.assert_is(401, "auth.required", "a guest");
    }
}
