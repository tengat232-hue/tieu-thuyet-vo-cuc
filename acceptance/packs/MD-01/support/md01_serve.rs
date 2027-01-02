//! Acceptance tests for MD-01, part `serve`: only finished pictures leave the store.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/MD-01/`.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::body::Body;
use kernel::MediaId;
use media::api::{MediaPurpose, OwnerKind, OwnerRef, attach, block, unblock};
use platform::ports::LocalStore;
use serde_json::Value;
use uuid::Uuid;

use super::picture::cover;
use super::pool::Causes;
use super::site::*;

/// A folder of this test, gone at its end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("md01-{}", Uuid::now_v7()));
        fs::create_dir_all(path.join("store")).expect("a folder");
        Self(path)
    }

    /// Where PL-03 puts the files of this hash.
    fn sizes_of(&self, hash: &str) -> PathBuf {
        let store = self.0.join("store/v");
        store.join(&hash[..2]).join(&hash[2..4]).join(hash)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn on_disk() -> (Folder, Site) {
    let folder = Folder::new();
    let store = LocalStore::open(folder.0.join("store"));
    let store = store.expect("the store").with_min_free(0);
    let site = Site::with(Arc::new(store), start()).await;
    (folder, site)
}

async fn get_if(site: &Site, address: &str, etag: &str) -> Answer {
    let request = from("GET", address, None).header("if-none-match", etag);
    site.send(request.body(Body::empty()).unwrap()).await
}

const SIZES: [&str; 4] = ["s", "m", "l", "og"];
const FOR_EVER: &str = "public, max-age=31536000, immutable";

#[tokio::test]
async fn path_is_closed() {
    let (folder, site) = on_disk().await;
    let chi = author();
    let file = cover(10);
    let hash = sha(&file);
    let picture = site.processed(&chi, &file).await;
    let mut etags = Vec::new();
    for size in SIZES {
        let address = url(&picture, size);
        let answer = site.get(&address).await;
        assert_eq!(answer.status, 200, "{size}");
        assert_eq!(answer.bytes, site.size(&picture, size).await, "{size}");
        let length = answer.bytes.len().to_string();
        #[rustfmt::skip]
        let headers = [
            ("content-type", "image/webp"),
            ("cache-control", FOR_EVER),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", "default-src 'none'; sandbox"),
            ("content-disposition", "inline"),
            ("content-length", length.as_str()),
        ];
        for (name, value) in headers {
            assert_eq!(answer.header(name), Some(value), "{size}: {name}");
        }
        assert_eq!(answer.header("set-cookie"), None);
        etags.push(answer.header("etag").expect("an ETag").to_owned());
    }
    let address = url(&picture, "m");
    let etag = etags[1].clone();
    assert!(etag.starts_with('"') && etag.ends_with('"') && etag.len() > 2);
    etags.sort();
    etags.dedup();
    assert_eq!(etags.len(), 4, "each size has its own");

    let request = from("HEAD", &address, None).body(Body::empty()).unwrap();
    let head = site.send(request).await;
    assert_eq!((head.status, head.bytes.len()), (200, 0));
    for known in [
        etag.clone(),
        format!("W/{etag}"),
        format!("\"x\", {etag}"),
        "*".to_owned(),
    ] {
        let answer = get_if(&site, &address, &known).await;
        assert_eq!((answer.status, answer.bytes.len()), (304, 0), "{known}");
        assert_eq!(answer.header("etag"), Some(etag.as_str()));
        assert_eq!(answer.header("cache-control"), Some(FOR_EVER));
    }
    for other in ["\"x\"", etag.trim_matches('"')] {
        assert_eq!(get_if(&site, &address, other).await.status, 200, "{other}");
    }

    // A file and a link that lie in the folder, but are no size of the picture.
    let secret = folder.0.join("secret");
    fs::write(&secret, "SECRET").unwrap();
    fs::write(folder.sizes_of(&hash).join("planted.webp"), "SECRET").unwrap();
    symlink(&secret, folder.sizes_of(&hash).join("link.webp")).unwrap();

    let name = address.rsplit_once('/').unwrap().1.to_owned();
    let stem = name.strip_suffix(".webp").unwrap();
    let upper = hash.to_uppercase();
    assert_ne!(upper, hash);
    let unknown = "ab".repeat(32);
    let nothing = site.get(&format!("/media/v/{unknown}/{name}")).await;
    nothing.assert_is(404, "media.not_found", "an unknown hash");
    assert_eq!(nothing.header("cache-control"), Some("no-store"));
    site.shelf.asked();
    for path in [
        format!("v/{hash}/nothing.webp"),
        format!("v/{hash}/planted.webp"),
        format!("v/{hash}/link.webp"),
        format!("v/{hash}/{stem}"),
        format!("v/{hash}/{stem}.png"),
        format!("v/{hash}/{stem}.WEBP"),
        format!("v/{hash}/{}.webp", stem.to_uppercase()),
        format!("v/{hash}/{name}/"),
        format!("v/{hash}/{name}%00"),
        format!("v/{hash}/%20{name}"),
        format!("v/{hash}/"),
        format!("v/{hash}"),
        "v/".to_owned(),
        format!("v/{upper}/{name}"),
        format!("v/{}/{name}", &hash[1..]),
        format!("v/{hash}0/{name}"),
        format!("orig/{hash}"),
        format!("v/orig/{hash}.webp"),
        format!("v/{hash}/../../orig/{hash}"),
        format!("v/{hash}/..%2f..%2forig%2f{hash}"),
        format!("v/{hash}/..%2f..%2f..%2f..%2f..%2f..%2fsecret"),
        format!("v/..%2forig/{hash}"),
        format!("v/{hash}/..%5c..%5corig%5c{hash}"),
        format!("v/{hash}/%252e%252e%252f%252e%252e%252forig%252f{hash}"),
        format!("v/{hash}/%2e%2e/{hash}/{name}"),
        format!("v/{hash}/%2fetc%2fpasswd"),
        format!("v%2f{hash}%2f{name}/x"),
        "tmp/x".to_owned(),
    ] {
        let answer = site.get(&format!("/media/{path}")).await;
        answer.assert_is(404, "media.not_found", &path);
        assert_eq!(answer.bytes, nothing.bytes, "{path}");
        assert_eq!(answer.header("cache-control"), Some("no-store"), "{path}");
        assert_eq!(answer.header("etag"), None, "{path}");
        assert_eq!(site.shelf.asked(), [""; 0], "{path}: the store was asked");
    }

    // A link in the place of a real size is not followed.
    let real = folder.sizes_of(&hash).join(&name);
    fs::remove_file(&real).unwrap();
    symlink(&secret, &real).unwrap();
    let answer = site.get(&address).await;
    assert!([404, 503].contains(&answer.status), "{}", answer.status);
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    // The file is gone, and the store is out of order.
    fs::remove_file(&real).unwrap();
    let answer = site.get(&address).await;
    answer.assert_is(404, "media.not_found", "the file is gone");
    site.shelf.broken.store(true, Ordering::SeqCst);
    let causes = Causes::default();
    let log = tracing::subscriber::set_default(causes.clone());
    let answer = site.get(&address).await;
    drop(log);
    answer.assert_is(503, "server.not_ready", "no store");
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    // The reader is not told why, the log is.
    let causes = causes.take();
    let reason = causes.iter().filter(|c| c.contains("the disk is gone"));
    assert_eq!(reason.count(), 1, "{causes:?}");
}

fn number(picture: &Value) -> MediaId {
    MediaId::from_uuid(Uuid::parse_str(picture["id"].as_str().unwrap()).unwrap())
}

async fn set_blocked(site: &Site, id: MediaId, blocked: bool) {
    let mut tx = site.state.db.pool().begin().await.unwrap();
    if blocked {
        block(&mut tx, id).await.expect("block");
    } else {
        unblock(&mut tx, id).await.expect("unblock");
    }
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn blocked_is_gone_and_comes_back() {
    let (_folder, site) = on_disk().await;
    let (chi, dung) = (author(), author());
    let file = cover(11);
    let original = format!("orig/{}", sha(&file));
    let picture = site.processed(&chi, &file).await;
    let twin = site.processed(&dung, &file).await;
    let other = site.processed(&chi, &cover(12)).await;
    let address = url(&picture, "l");
    let before = site.shelf.everything().await;
    let first = site.get(&address).await;
    let etag = first.header("etag").unwrap().to_owned();

    // A block that is taken back in the same transaction leaves nothing behind.
    let mut tx = site.state.db.pool().begin().await.unwrap();
    block(&mut tx, number(&picture)).await.expect("block");
    tx.rollback().await.unwrap();
    assert!(site.waiting().await.is_empty());
    assert_eq!(site.get(&address).await.status, 200);

    // From the commit on, although the files are still there.
    set_blocked(&site, number(&picture), true).await;
    site.shelf.asked();
    for step in ["at once", "after the work"] {
        for size in SIZES {
            let address = url(&twin, size);
            for answer in [
                site.get(&address).await,
                get_if(&site, &address, &etag).await,
                get_if(&site, &address, "*").await,
            ] {
                answer.assert_is(410, "media.blocked", step);
                assert_eq!(answer.header("cache-control"), Some("no-store"));
                assert_eq!(answer.header("etag"), None);
            }
        }
        if step == "at once" {
            assert_eq!(site.shelf.asked(), [""; 0], "no need to ask the store");
        }
        site.work().await;
        let files = site.shelf.files_of(&sha(&file)).await;
        assert_eq!(files, [original.as_str()], "{step}: only the original");
    }
    assert_eq!(site.get(&url(&other, "l")).await.status, 200);

    // Nobody can bring it in again.
    let stored = site.stored().await;
    for person in [&chi, &dung, &author()] {
        let answer = site.offer(person, &file).await;
        answer.assert_is(422, "media.blocked", "sent again");
    }
    assert_eq!(site.stored().await, stored, "something was stored");

    // The clean-up never touches it, however old it is and although nobody uses it.
    site.pass(400 * DAY);
    site.clean_up().await;
    assert_eq!(site.shelf.files_of(&sha(&file)).await, [original]);
    assert_eq!(site.rows().await, 2, "the two rows of the blocked picture");

    set_blocked(&site, number(&twin), false).await;
    site.work().await;
    let again = site.get(&address).await;
    assert_eq!(again.status, 200, "after unblock");
    assert_eq!(again.bytes, first.bytes, "the same picture");
    assert_eq!(again.header("cache-control"), Some(FOR_EVER));
    for (key, bytes) in site.shelf.everything().await {
        assert_eq!(before.get(&key), Some(&bytes), "{key}");
    }
    assert_eq!(site.shelf.files_of(&sha(&file)).await.len(), 5);
    for (person, picture) in [(&chi, &picture), (&dung, &twin)] {
        let id = picture["id"].as_str().unwrap();
        assert_eq!(&site.look(person, id).await.json(), picture);
    }
    site.accepted(&chi, &file).await;
}

/// Blocked while it still waits for the worker.
#[tokio::test]
async fn blocked_before_the_work() {
    let (_folder, site) = on_disk().await;
    let chi = author();
    let file = cover(13);
    let id = site.accepted(&chi, &file).await;
    let picture = site.look(&chi, &id).await.json();
    set_blocked(&site, number(&picture), true).await;
    site.work().await;
    assert_ne!(site.look(&chi, &id).await.json()["state"], "ready");
    assert_eq!(site.shelf.files_of(&sha(&file)).await.len(), 1);

    set_blocked(&site, number(&picture), false).await;
    site.work().await;
    let picture = site.look(&chi, &id).await.json();
    assert_eq!(site.get(&url(&picture, "l")).await.status, 200);

    // Twice is once: the same answer, and no more work.
    let media = number(&picture);
    let to = OwnerRef {
        kind: OwnerKind::Story,
        id: Uuid::now_v7(),
    };
    let mut conn = site.state.db.pool().acquire().await.unwrap();
    let used = attach(&mut conn, media, chi.id, MediaPurpose::Cover, to.clone()).await;
    used.expect("attach");
    let users = block(&mut conn, media).await.expect("block");
    assert_eq!(users, std::slice::from_ref(&to));
    let jobs = site.waiting().await;
    assert!(!jobs.is_empty(), "the sizes must go");
    let users = block(&mut conn, media).await.expect("block again");
    assert_eq!(users, std::slice::from_ref(&to), "the second block");
    assert_eq!(site.waiting().await, jobs, "the second block");
    site.work().await;
    unblock(&mut conn, media).await.expect("unblock");
    let jobs = site.waiting().await;
    assert!(!jobs.is_empty(), "the sizes must come back");
    unblock(&mut conn, media).await.expect("unblock again");
    assert_eq!(site.waiting().await, jobs, "the second unblock");
}
