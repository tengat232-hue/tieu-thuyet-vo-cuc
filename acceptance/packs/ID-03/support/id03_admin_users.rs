//! ID-03: finding accounts, and what staff see of an address.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::site::{Account, Answer, Browser, Site};

/// Percent-encoded, every byte.
fn encoded(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

fn query(q: &str) -> String {
    format!("/admin/users?q={}", encoded(q))
}

fn handles(answer: &Answer) -> Vec<&str> {
    answer.body["items"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|item| item["handle"].as_str().expect("a handle"))
        .collect()
}

async fn find(site: &Site, browser: &mut Browser, q: &str) -> Vec<String> {
    let answer = browser.get(site, &query(q)).await;
    assert_eq!(answer.seen(), (200, ""), "{q}: {}", answer.body);
    assert!(!answer.body.to_string().contains("example.com"), "{q}");
    handles(&answer).into_iter().map(str::to_owned).collect()
}

async fn rename(site: &Site, account: &mut Account, handle: &str) {
    sqlx::query("update identity.users set handle = $2 where id = $1")
        .bind(account.id.as_uuid())
        .bind(handle)
        .execute(&site.look)
        .await
        .expect("rename");
    account.handle = handle.to_owned();
}

#[tokio::test]
async fn access_matrix() {
    let site = Site::new().await;
    let binh = site.person("binh").await;
    let path = format!("/admin/users/{}", binh.id);
    let masked = "b***@example.com";
    for (name, mfa, address) in [
        ("ha", true, Some(masked)),
        ("khoa", true, Some(masked)),
        ("phuc", true, Some(binh.email.as_str())),
        ("an", true, Some(binh.email.as_str())),
        ("ha", false, None),
        ("vy", false, None),
        ("phuc", false, None),
        ("chi", false, None),
    ] {
        let person = site.person(name).await;
        let mut browser = site.browser(&person, mfa).await;
        let answer = browser.get(&site, &path).await;
        let list = browser.get(&site, &query(&binh.email)).await;
        let Some(address) = address else {
            assert_eq!((answer.status, list.status), (403, 403), "{name}");
            assert!(!answer.body.to_string().contains("example.com"));
            continue;
        };
        assert_eq!(answer.seen(), (200, ""), "{name}: {}", answer.body);
        let body = &answer.body;
        assert_eq!(body["email"], address, "{name}");
        assert_eq!(body["handle"], binh.handle.as_str());
        assert_eq!(body["id"], binh.id.to_string());
        assert_eq!(body["status"], "active");
        assert_eq!(body["roles"], json!(["reader"]));
        assert_eq!(body["verified"], true);
        assert_eq!(body["mfaEnabled"], false);
        assert_eq!(handles(&list), [binh.handle.as_str()], "{name}");
        if address == masked {
            for text in [body.to_string(), list.body.to_string()] {
                assert!(!text.contains(&binh.email), "{name}: {text}");
            }
        }
    }
    let khoa = site.person("khoa").await;
    let mut browser = site.browser(&khoa, true).await;
    for id in [kernel::UserId::new().to_string(), "x".to_owned()] {
        let answer = browser.get(&site, &format!("/admin/users/{id}")).await;
        assert_eq!(answer.seen(), (404, "auth.user_not_found"), "{id}");
    }
    search(&site, &mut browser).await;
    pages(&site, &mut browser).await;
}

/// By the start of the handle, or by the complete address: never by a part of it.
async fn search(site: &Site, browser: &mut Browser) {
    let mut mai = site.person("mai").await;
    let mut other = site.person("mai").await;
    rename(site, &mut mai, "zu_yen_1").await;
    rename(site, &mut other, "zuxyen_1").await;
    let both = ["zu_yen_1", "zuxyen_1"].map(str::to_owned);
    assert_eq!(find(site, browser, "zu_").await, both[..1], "`_` is itself");
    assert_eq!(find(site, browser, "zux").await, both[1..]);
    assert_eq!(find(site, browser, "ZU_YEN_1").await, both[..1]);
    assert_eq!(find(site, browser, " zu_yen ").await, both[..1]);
    for nothing in ["zu%", "%yen", "yen_1", "zu\\_", "zuu", "%%%", "___"] {
        let found = find(site, browser, nothing).await;
        assert!(found.is_empty(), "{nothing}: {found:?}");
    }

    let whole = mai.email.to_uppercase();
    assert_eq!(find(site, browser, &mai.email).await, both[..1]);
    assert_eq!(find(site, browser, &format!(" {whole} ")).await, both[..1]);
    let length = mai.email.len();
    for part in [
        &mai.email[..length - 1],
        &mai.email[..4],
        &mai.email[1..],
        "@example.com",
        "%@example.com",
    ] {
        let found = find(site, browser, part).await;
        assert!(found.is_empty(), "{part}: {found:?}");
    }

    for short in ["", "z", "zu", "zu ", "%%", " \t "] {
        let answer = browser.get(site, &query(short)).await;
        let expected = (422, "auth.search_invalid");
        assert_eq!(answer.seen(), expected, "{short:?}");
        assert_eq!(answer.fields(), ["q"], "{short:?}");
    }
    let answer = browser.get(site, "/admin/users").await;
    assert_eq!(answer.seen(), (422, "auth.search_invalid"), "no q");
}

/// 120 accounts in pages of at most 50, in the order of their handles, while others come.
async fn pages(site: &Site, browser: &mut Browser) {
    let add = |start: i32, end: i32, prefix: &'static str| async move {
        sqlx::query(
            "insert into identity.users (id, handle, email, display_name, status)
             select gen_random_uuid(), $3 || lpad(n::text, 4, '0'),
                    $3 || n || '@example.com', 'x', 'active'
             from generate_series($1, $2) n",
        )
        .bind(start)
        .bind(end)
        .bind(prefix)
        .execute(&site.look)
        .await
        .expect("insert");
    };
    add(1, 120, "qua_m").await;
    let mut found = Vec::new();
    let mut cursor = String::new();
    for page in 0..20 {
        let path = format!("{}{cursor}", query("qua_"));
        let answer = browser.get(site, &path).await;
        assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
        let part = handles(&answer);
        assert!(part.len() <= 50, "{} in one page", part.len());
        found.extend(part.into_iter().map(str::to_owned));
        // In front of everything that was shown.
        add(page, page, "qua_a").await;
        let Value::String(next) = &answer.body["nextCursor"] else {
            break;
        };
        cursor = format!("&cursor={}", encoded(next));
    }
    let expected: Vec<String> = (1..=120).map(|n| format!("qua_m{n:04}")).collect();
    assert_eq!(found, expected);
    let different: BTreeSet<&String> = found.iter().collect();
    assert_eq!(different.len(), 120);
    let path = format!("{}&cursor=x", query("qua_"));
    let answer = browser.get(site, &path).await;
    assert_eq!(answer.seen(), (422, "pagination.bad_cursor"));
}
