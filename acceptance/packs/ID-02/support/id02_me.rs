//! `me`: what an account sees of itself, and what it may change.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use std::collections::BTreeSet;

use identity::api::users_public;
use kernel::Capability;
use serde_json::{Value, json};

use crate::ears::Ears;
use crate::site::{Account, Browser, REQUIRED, SESSION, Site, hex};

const FIELDS: [&str; 8] = [
    "bio",
    "capabilities",
    "displayName",
    "handle",
    "id",
    "mfaEnabled",
    "roles",
    "verified",
];

/// A name like any other: plain text, which the page shows as it is.
const PLAIN: &str = "<script>1</script>";

/// The texts of a list, sorted.
fn sorted(list: &Value) -> BTreeSet<String> {
    let list = list.as_array().expect("a list");
    let texts = list.iter().map(|v| v.as_str().expect("a text").to_owned());
    let all: BTreeSet<String> = texts.collect();
    assert_eq!(all.len(), list.len(), "one of them stands there twice");
    all
}

async fn names(site: &Site, sql: &str, account: &Account) -> BTreeSet<String> {
    let names: Vec<String> = sqlx::query_scalar(sql)
        .bind(account.id.as_uuid())
        .fetch_all(&site.look)
        .await
        .expect("the names");
    names.into_iter().collect()
}

#[tokio::test]
async fn shape() {
    let site = Site::new().await;
    assert_eq!(Browser::new().me(&site).await.seen(), REQUIRED, "a guest");
    let ears = Ears::open(&site).await;
    for (name, mfa, verified) in [
        ("an", true, true),
        ("phuc", true, true),
        ("ha", true, true),
        ("khoa", true, true),
        ("vy", false, true),
        ("chi", false, true),
        ("dung", false, true),
        ("binh", false, true),
        ("mai", false, true),
        ("lan", false, false),
    ] {
        let person = site.person(name).await;
        let mut browser = site.browser(&person, mfa).await;
        browser.me(&site).await;
        ears.queries();
        let answer = browser.me(&site).await;
        let queries = ears.queries();
        assert_eq!(queries.len(), 1, "one query for {name}: {queries:?}");
        assert_eq!(answer.seen(), (200, ""), "{name}: {}", answer.text);

        // One field more is a failure, whatever it holds.
        let object = answer.body.as_object().expect("an object");
        let fields: BTreeSet<&str> = object.keys().map(String::as_str).collect();
        assert_eq!(fields, BTreeSet::from(FIELDS), "{name}");
        let body = &answer.body;
        assert_eq!(body["id"], json!(person.id.as_uuid()), "{name}");
        assert_eq!(body["handle"], person.handle.as_str());
        assert_eq!(body["displayName"], name);
        assert_eq!(body["bio"], "");
        assert_eq!(body["verified"], verified, "{name}");
        assert_eq!(body["mfaEnabled"], mfa, "{name}");
        let roles = "select r.key::text from identity.user_roles u
                     join identity.roles r on r.id = u.role_id where u.user_id = $1";
        let roles = names(&site, roles, &person).await;
        assert_eq!(sorted(&body["roles"]), roles, "{name}");
        let capabilities = if name == "an" {
            Capability::ALL.iter().map(ToString::to_string).collect()
        } else {
            let sql = "select c.capability from identity.user_roles u
                       join identity.role_capabilities c on c.role_id = u.role_id
                       where u.user_id = $1";
            names(&site, sql, &person).await
        };
        assert_eq!(sorted(&body["capabilities"]), capabilities, "{name}");
        for secret in [
            person.email.as_str(),
            "$argon2",
            &browser.cookies[SESSION],
            &hex(&person.secret),
        ] {
            assert!(!answer.text.contains(secret), "{name} sees {secret}");
        }
    }
    // A sanction ends the sessions. One that is still in the table is a guest.
    for name in ["son", "tu"] {
        let person = site.person(name).await;
        let mut browser = site.browser(&person, false).await;
        assert_eq!(browser.me(&site).await.seen(), REQUIRED, "{name}");
    }
}

/// Name and bio as others see them.
async fn shown(site: &Site, account: &Account) -> (String, String) {
    let mut conn = site.look.acquire().await.expect("a connection");
    let public = users_public(&mut conn, &[account.id])
        .await
        .expect("the public name");
    let bio: String = sqlx::query_scalar("select bio from identity.users where id = $1")
        .bind(account.id.as_uuid())
        .fetch_one(&mut *conn)
        .await
        .expect("the bio");
    (public[0].display_name.clone(), bio)
}

#[tokio::test]
async fn a_change_is_visible_at_once() {
    let site = Site::new().await;
    let lan = site.person("lan").await;
    let mut browser = site.browser(&lan, false).await;
    let letters = |n: usize| "e\u{302}\u{301}".repeat(n);
    let whole = |n: usize| "ế".repeat(n);

    for (name, stored) in [
        ("L", "L"),
        (letters(40).as_str(), whole(40).as_str()),
        ("  Kie\u{302}\u{301}m Tôn  ", "Kiếm Tôn"),
        ("Lan 🌸", "Lan 🌸"),
        (PLAIN, PLAIN),
    ] {
        let body = json!({ "displayName": name });
        let answer = browser.send(&site, "PATCH", "/me", body).await;
        assert_eq!(answer.seen(), (200, ""), "{name}: {}", answer.text);
        assert_eq!(answer.body["displayName"], stored);
        assert_eq!(answer.body, browser.me(&site).await.body, "{name}");
        let now = shown(&site, &lan).await;
        assert_eq!(now, (stored.to_owned(), String::new()));
    }
    for (bio, stored) in [
        (letters(500).as_str(), whole(500).as_str()),
        (" một\r\nhai 👩\u{200D}👧 ", "một\nhai 👩\u{200D}👧"),
        ("   ", ""),
        ("Tôi viết truyện.", "Tôi viết truyện."),
    ] {
        let body = json!({ "bio": bio });
        let answer = browser.send(&site, "PATCH", "/me", body).await;
        assert_eq!(answer.seen(), (200, ""), "{bio}: {}", answer.text);
        assert_eq!(answer.body["bio"], stored);
        let now = shown(&site, &lan).await;
        assert_eq!(now, (PLAIN.to_owned(), stored.to_owned()));
    }

    // Refused: the right field, and nothing changed, also not the field that was right.
    let before = site.picture(&lan).await;
    let mut refused = Vec::new();
    for name in [
        "",
        "   ",
        "\u{200B}",
        "Lan\nMai",
        "Lan\u{202E}Mai",
        "Lan\u{200B}Mai",
        "Lan\u{3164}Mai",
        "Lan\u{7}Mai",
        &letters(41),
    ] {
        let body = json!({ "displayName": name, "bio": "mới" });
        refused.push((body, "displayName", "auth.display_name_invalid"));
    }
    for bio in ["mới\u{202E}", "mới\tmới", &letters(501)] {
        let body = json!({ "displayName": "Mới", "bio": bio });
        refused.push((body, "bio", "auth.bio_invalid"));
    }
    for (body, field, code) in refused {
        let shown = body.to_string();
        let answer = browser.send(&site, "PATCH", "/me", body).await;
        assert_eq!(answer.seen(), (422, code), "{shown}: {}", answer.text);
        assert_eq!(answer.fields(), [field], "{shown}");
        assert_eq!(site.picture(&lan).await, before, "{shown}");
    }

    // What is not named stays. Nothing but these two fields can be changed.
    for body in [
        json!({}),
        json!({ "displayName": null, "bio": null }),
        json!({ "handle": "admin", "roles": ["admin"], "verified": true }),
    ] {
        let shown = body.to_string();
        let answer = browser.send(&site, "PATCH", "/me", body).await;
        assert!([200, 422].contains(&answer.status), "{shown}");
        let now = browser.me(&site).await.body;
        assert_eq!(now["displayName"], PLAIN, "{shown}");
        assert_eq!(now["bio"], "Tôi viết truyện.", "{shown}");
        assert_eq!(now["handle"], lan.handle.as_str(), "{shown}");
        assert_eq!(now["roles"], json!(["reader"]), "{shown}");
        assert_eq!(now["verified"], false, "{shown}");
    }
    let body = json!({ "displayName": "Khách" });
    let answer = Browser::new().send(&site, "PATCH", "/me", body).await;
    assert_eq!(answer.seen(), REQUIRED);
}
