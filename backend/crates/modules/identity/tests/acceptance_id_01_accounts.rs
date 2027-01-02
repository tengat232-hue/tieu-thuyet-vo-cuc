//! Acceptance tests for ID-01: passwords, what a login answers, sessions, and the owner.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id01_app.rs"]
mod app;
#[path = "support/id01_site.rs"]
mod site;
#[path = "support/id01_wire.rs"]
mod wire;

use site::{Browser, DAY, DEVICE, PASSWORD, SESSION, Site, WRONG, logged_in, set_cookies};
use wire::Answer;

const BAD: (u16, &str) = (401, "auth.bad_credentials");
const LATER: (u16, &str) = (429, "request.rate_limited");

mod throttle {
    use serde_json::json;
    use tokio::task::JoinSet;

    use super::*;

    /// Guesses at the same moment do not all see the counter from before the first one.
    #[tokio::test]
    async fn parallel_guesses_are_counted() {
        let site = Site::new(false).await;
        let (binh, mai) = (site.person("binh").await, site.person("mai").await);
        let one = Browser::new();
        for (what, email, free, browsers) in [
            ("one address", &binh.email, 5, vec![one; 10]),
            (
                "many addresses",
                &mai.email,
                20,
                (0..24).map(|_| Browser::new()).collect(),
            ),
        ] {
            let body = json!({ "email": email, "password": WRONG });
            let mut guesses = JoinSet::new();
            for browser in &browsers {
                let request = browser.request("POST", "/auth/login", Some(&body));
                guesses.spawn(wire::answer(site.router.clone(), request));
            }
            let answers = guesses.join_all().await;
            let reached = answers.iter().filter(|a| a.seen() == BAD).count();
            let refused = answers.iter().filter(|a| a.seen() == LATER).count();
            assert_eq!((reached, refused), (free, browsers.len() - free), "{what}");
        }
    }
}

mod password {
    use identity::api::testing::set_password;

    use super::*;

    #[tokio::test]
    async fn policy_boundaries() {
        let site = Site::new(false).await;
        let binh = site.person("binh").await;
        let mut conn = site.state.db.pool().acquire().await.unwrap();
        // é is one character after NFC, however it is typed; 🗡 is one of four bytes.
        for (password, reason) in [
            (String::new(), "too_short"),
            ("xq7!vé2".to_owned(), "too_short"),
            ("xq7!ve\u{301}2".to_owned(), "too_short"),
            ("e\u{301}".repeat(7), "too_short"),
            ("🗡".repeat(129), "too_long"),
            ("password".to_owned(), "not_allowed"),
            ("12345678".to_owned(), "not_allowed"),
            ("123456789".to_owned(), "not_allowed"),
            ("1234567890".to_owned(), "not_allowed"),
            ("iloveyou".to_owned(), "not_allowed"),
            ("PassWord".to_owned(), "not_allowed"),
            ("ILOVEYOU".to_owned(), "not_allowed"),
            ("11111111".to_owned(), "not_allowed"),
        ] {
            let before = site.picture(binh.id).await;
            let error = set_password(&mut conn, binh.id, &password)
                .await
                .expect_err(reason);
            assert_eq!((error.status, error.code), (422, "auth.password_weak"));
            let fields = error.fields.expect("the field");
            assert_eq!(fields.get("password"), Some(&reason), "{password:?}");
            assert_eq!(fields.len(), 1);
            assert_eq!(site.picture(binh.id).await, before, "{password:?}");
        }
        for password in [
            "xq7!vé2k".to_owned(),
            "e\u{301}".repeat(128),
            "🗡".repeat(128),
            site::PASSWORD_DECOMPOSED.to_owned(),
        ] {
            set_password(&mut conn, binh.id, &password)
                .await
                .unwrap_or_else(|e| panic!("{password:?}: {}", e.code));
            let mut browser = Browser::new();
            let answer = browser.login(&site, &binh.email, &password).await;
            assert_eq!(answer.seen(), (200, ""), "{password:?}");
        }
        // Typed on another keyboard.
        logged_in(&site, &binh.email).await;
        let stored: String =
            sqlx::query_scalar("select password_hash from identity.credentials where user_id = $1")
                .bind(binh.id.as_uuid())
                .fetch_one(&site.look)
                .await
                .unwrap();
        assert!(
            stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{stored}"
        );
    }
}

mod login {
    use std::time::Duration;

    use identity::api::testing;
    use kernel::Timestamp;
    use serde_json::{Value, json};
    use site::{CSRF, LOGGED_IN, altered, altered_twice};

    use super::*;

    /// A refusal: status, code, no cookie, and the account is as before.
    async fn refused(site: &Site, person: &site::Account, password: &str, what: &str) -> Answer {
        let before = site.picture(person.id).await;
        let mut browser = Browser::new();
        let answer = browser.login(site, &person.email, password).await;
        assert!(set_cookies(&answer).is_empty(), "{what}");
        assert_eq!(site.picture(person.id).await, before, "{what}");
        answer
    }

    fn without_id(answer: &Answer) -> Value {
        let mut body = answer.body.clone();
        body["error"]["requestId"] = Value::Null;
        body
    }

    #[tokio::test]
    async fn table_of_states() {
        let site = Site::new(false).await;
        let unknown = Browser::new()
            .login(&site, "nobody@example.com", PASSWORD)
            .await;
        assert_eq!(unknown.seen(), BAD);
        unknown.assert_envelope("unknown");
        assert!(unknown.body["error"]["details"].is_null());

        // Wrong: everybody looks the same, also somebody who has no password.
        for name in ["binh", "lan", "son", "tu", "ha", "vy", "an"] {
            let person = site.person(name).await;
            let answer = refused(&site, &person, WRONG, name).await;
            assert_eq!(answer.seen(), BAD, "{name}");
            assert_eq!(without_id(&answer), without_id(&unknown), "{name}");
        }
        let empty = site.person("mai").await;
        site.run(
            "delete from identity.credentials where user_id = $1",
            empty.id,
        )
        .await;
        let answer = refused(&site, &empty, PASSWORD, "no password").await;
        assert_eq!(without_id(&answer), without_id(&unknown));

        // Right: a session.
        for (name, verified) in [("binh", true), ("lan", false), ("vy", true)] {
            let person = site.person(name).await;
            let mut browser = Browser::new();
            let typed = format!("  {} ", person.email.to_uppercase());
            let answer = browser.login(&site, &typed, PASSWORD).await;
            assert_eq!(answer.seen(), (200, ""), "{name}");
            assert_eq!(answer.body["mfaRequired"], false, "{name}");
            assert!(answer.body["mfaTicket"].is_null(), "{name}");
            let me = browser.who(&site).await;
            assert_eq!(me["id"], json!(person.id.as_uuid()), "{name}");
            assert_eq!(me["verified"], verified, "{name}");
            assert_eq!(me["mfa"], false, "{name}");
        }

        // Suspended until a moment, and not a second longer.
        let son = site.person("son").await;
        let end = Timestamp::from_offset(site.now().as_offset() + Duration::from_secs(7_200));
        for seconds in [0, 7_199] {
            site.pass(seconds);
            let answer = refused(&site, &son, PASSWORD, "son").await;
            assert_eq!(answer.seen(), (403, "auth.suspended"));
            let details = answer.body["error"]["details"].as_object().unwrap();
            assert_eq!(details.len(), 2, "{details:?}");
            assert!(details.contains_key("reason"));
            let until: Timestamp = serde_json::from_value(details["until"].clone()).unwrap();
            assert_eq!(until.as_offset(), end.as_offset());
        }
        site.pass(1);
        assert!(!logged_in(&site, &son.email).await.is_guest(&site).await);

        // A suspension without an end does not end.
        let son = site.person("son").await;
        site.run(
            "update identity.users set suspended_until = null where id = $1",
            son.id,
        )
        .await;
        for seconds in [0, 7_200, 400 * DAY] {
            site.pass(seconds);
            let answer = refused(&site, &son, PASSWORD, "son, no end").await;
            assert_eq!(answer.seen(), (403, "auth.suspended"));
            let details = &answer.body["error"]["details"];
            assert_eq!(details, &json!({ "reason": null, "until": null }));
        }
        let cookie = site.session(son.id, false).await;
        let browser = Browser::new().with(SESSION, &cookie);
        assert!(browser.is_guest(&site).await, "a session from before");

        let tu = site.person("tu").await;
        let answer = refused(&site, &tu, PASSWORD, "tu").await;
        assert_eq!(answer.seen(), (403, "auth.banned"));
        let details = answer.body["error"]["details"].as_object().unwrap();
        assert_eq!(details.keys().collect::<Vec<_>>(), ["reason"]);

        // Whoever left can come back for 30 days.
        for (name, status) in [("binh", "active"), ("lan", "unverified")] {
            let person = site.person(name).await;
            let gone = site.now().as_offset();
            sqlx::query(
                "update identity.users set status = 'deleted', deleted_at = $2 where id = $1",
            )
            .bind(person.id.as_uuid())
            .bind(gone)
            .execute(&site.look)
            .await
            .unwrap();
            site.pass(30 * DAY);
            let answer = refused(&site, &person, WRONG, "deleted").await;
            assert_eq!(without_id(&answer), without_id(&unknown));
            sqlx::query("update identity.users set deleted_at = $2 where id = $1")
                .bind(person.id.as_uuid())
                .bind(gone - Duration::from_secs(1))
                .execute(&site.look)
                .await
                .unwrap();
            let answer = refused(&site, &person, PASSWORD, "too late").await;
            assert_eq!(without_id(&answer), without_id(&unknown));
            sqlx::query("update identity.users set deleted_at = $2 where id = $1")
                .bind(person.id.as_uuid())
                .bind(gone)
                .execute(&site.look)
                .await
                .unwrap();
            assert!(!logged_in(&site, &person.email).await.is_guest(&site).await);
            let back: (String, bool) = sqlx::query_as(
                "select status, deleted_at is null from identity.users where id = $1",
            )
            .bind(person.id.as_uuid())
            .fetch_one(&site.look)
            .await
            .unwrap();
            assert_eq!(back, (status.to_owned(), true));
        }

        sanctions_outlive_a_deletion(&site, &unknown).await;
        tickets(&site).await;
    }

    async fn leave(site: &Site, person: &site::Account, set: &str) {
        let sql = format!("update identity.users set {set}, deleted_at = $2 where id = $1");
        sqlx::query(&sql)
            .bind(person.id.as_uuid())
            .bind(site.now().as_offset())
            .execute(&site.look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    async fn state_of(site: &Site, person: &site::Account) -> (String, bool, bool) {
        sqlx::query_as(
            "select status, deleted_at is null, suspended_until is null
             from identity.users where id = $1",
        )
        .bind(person.id.as_uuid())
        .fetch_one(&site.look)
        .await
        .unwrap()
    }

    /// Nobody gets rid of a suspension or a ban by leaving and coming back.
    async fn sanctions_outlive_a_deletion(site: &Site, unknown: &Answer) {
        // Suspended for 2 more hours, and deleted.
        let son = site.person("son").await;
        leave(site, &son, "status = 'deleted'").await;
        let answer = refused(site, &son, WRONG, "son has left").await;
        assert_eq!(without_id(&answer), without_id(unknown));
        for (seconds, what) in [(0, "comes back"), (7_199, "a second before the end")] {
            site.pass(seconds);
            let mut browser = Browser::new();
            let answer = browser.login(site, &son.email, PASSWORD).await;
            assert_eq!(answer.seen(), (403, "auth.suspended"), "{what}");
            assert!(!answer.body["error"]["details"]["until"].is_null());
            assert!(set_cookies(&answer).is_empty(), "{what}");
            assert_eq!(site.sessions_of(son.id).await, 0, "{what}");
            let now = state_of(site, &son).await;
            assert_eq!(now, ("suspended".to_owned(), true, false), "{what}");
        }
        site.pass(1);
        assert!(!logged_in(site, &son.email).await.is_guest(site).await);

        // The suspension ended while the account was deleted.
        let son = site.person("son").await;
        leave(site, &son, "status = 'deleted'").await;
        site.pass(7_200);
        assert!(!logged_in(site, &son.email).await.is_guest(site).await);
        let (status, back, _) = state_of(site, &son).await;
        assert_eq!((status.as_str(), back), ("active", true));

        // Banned: the state stays, the time of the deletion stands beside it.
        let tu = site.person("tu").await;
        leave(site, &tu, "status = 'banned'").await;
        for seconds in [0, 30 * DAY] {
            site.pass(seconds);
            let answer = refused(site, &tu, PASSWORD, "tu has left").await;
            assert_eq!(answer.seen(), (403, "auth.banned"));
        }
        site.pass(1);
        let answer = refused(site, &tu, PASSWORD, "tu, too late").await;
        assert_eq!(without_id(&answer), without_id(unknown));
        assert_eq!(state_of(site, &tu).await.0, "banned");

        // Deleted, and nobody knows since when: no way in.
        let binh = site.person("binh").await;
        sqlx::query("update identity.users set status = 'deleted' where id = $1")
            .bind(binh.id.as_uuid())
            .execute(&site.look)
            .await
            .unwrap();
        let answer = refused(site, &binh, PASSWORD, "no date").await;
        assert_eq!(without_id(&answer), without_id(unknown));
        assert_eq!(site.sessions_of(binh.id).await, 0);
    }

    /// With 2FA the password alone gives a ticket, and the ticket alone gives nothing.
    async fn tickets(site: &Site) {
        let ha = site.person("ha").await;
        let mut browser = Browser::new();
        let answer = browser.login(site, &ha.email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""));
        assert_eq!(answer.body["mfaRequired"], true);
        assert!(set_cookies(&answer).is_empty(), "no session, no device yet");
        assert_eq!(site.sessions_of(ha.id).await, 0);
        let ticket = answer.body["mfaTicket"].as_str().unwrap();
        assert!(!ticket.contains(&ha.email));
        for name in [SESSION, DEVICE] {
            let thief = Browser::new().with(name, ticket);
            assert!(thief.is_guest(site).await, "the ticket as {name}");
            let seen = thief.change(site).await;
            assert_eq!(seen, (401, "auth.required".to_owned()), "as {name}");
        }

        let user = |ticket: &str, address| testing::ticket_user(&site.state, ticket, address);
        let elsewhere = wire::new_address();
        assert_eq!(user(ticket, browser.address), Some(ha.id));
        assert_eq!(user(ticket, elsewhere), None);
        // Neither another user nor another time can be written into it.
        for place in 0..ticket.len() {
            let other = altered(ticket, place);
            assert_eq!(user(&other, browser.address), None, "character {place}");
        }
        for place in 0..ticket.len() - 1 {
            let other = altered_twice(ticket, place);
            assert_eq!(user(&other, browser.address), None, "from {place} on");
        }
        for other in ["", ".", "A", &format!("{ticket}A"), &ticket[1..]] {
            assert_eq!(user(other, browser.address), None, "{other:?}");
        }
        site.pass(300);
        assert_eq!(user(ticket, browser.address), Some(ha.id), "after 5 min");
        site.pass(1);
        assert_eq!(user(ticket, browser.address), None, "a second later");
    }

    #[tokio::test]
    async fn cookies_and_logout() {
        let _ = wire::log();
        let site = Site::new(false).await;
        let binh = site.person("binh").await;

        // The token against CSRF: readable by our scripts, new for everybody.
        let mut tokens = Vec::new();
        for _ in 0..2 {
            let mut browser = Browser::new();
            let mut request = browser.request("GET", "/auth/csrf", None);
            request.headers_mut().remove("cookie");
            let answer = site.send(request).await;
            assert_eq!(answer.seen(), (204, ""));
            let cookies = set_cookies(&answer);
            assert_eq!(cookies.len(), 1);
            let cookie = &cookies[CSRF];
            site::token_bytes(&cookie.value);
            for attribute in ["path=/", "secure", "samesite=lax"] {
                assert!(cookie.has(attribute), "{cookie:?}");
            }
            assert!(!cookie.has("httponly"), "{cookie:?}");
            browser.keep(&answer);
            let answer = browser.login(&site, &binh.email, PASSWORD).await;
            assert_eq!(answer.seen(), (200, ""), "with its own token");
            tokens.push(cookie.value.clone());
        }
        assert_ne!(tokens[0], tokens[1]);

        let mut browser = Browser::new();
        let answer = browser.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.header("cache-control"), Some("private, no-store"));
        let cookies = set_cookies(&answer);
        for (name, for_scripts, seconds) in [
            (SESSION, false, 90 * DAY),
            (LOGGED_IN, true, 90 * DAY),
            (DEVICE, false, 365 * DAY),
        ] {
            let cookie = &cookies[name];
            let age = format!("max-age={seconds}");
            for attribute in ["path=/", "secure", "samesite=lax", &age] {
                assert!(cookie.has(attribute), "{name}: {attribute}: {cookie:?}");
            }
            assert_eq!(cookie.has("httponly"), !for_scripts, "{name}");
            assert!(
                !cookie.attributes.iter().any(|a| a.starts_with("domain")),
                "{name}"
            );
        }
        assert_eq!(cookies[LOGGED_IN].value, "1");

        // Logout: the row, both cookies, and only this browser.
        let other = logged_in(&site, &binh.email).await;
        let old = browser.clone();
        let device = old.cookie(DEVICE).to_owned();
        let answer = browser.send(&site, "POST", "/auth/logout").await;
        assert_eq!(answer.seen(), (204, ""));
        let cookies = set_cookies(&answer);
        assert_eq!(cookies.keys().collect::<Vec<_>>(), [SESSION, LOGGED_IN]);
        for (name, cookie) in &cookies {
            for attribute in ["path=/", "secure", "max-age=0"] {
                assert!(cookie.has(attribute), "{name}: {cookie:?}");
            }
        }
        assert_eq!(browser.cookie(DEVICE), device, "still a known device");
        assert!(old.is_guest(&site).await);
        assert_eq!(old.change(&site).await.0, 401);
        assert!(!other.is_guest(&site).await);
        assert_eq!(site.sessions_of(binh.id).await, 3);
        let answer = browser.send(&site, "POST", "/auth/logout").await;
        assert_eq!(answer.seen(), (401, "auth.required"));

        // Nothing of this is in a log, however much is logged.
        let ha = site.person("ha").await;
        let answer = Browser::new().login(&site, &ha.email, PASSWORD).await;
        let ticket = answer.body["mfaTicket"].as_str().unwrap().to_owned();
        refused(&site, &binh, WRONG, "wrong").await;
        site.state.db.pool().close().await;
        for password in [PASSWORD, WRONG] {
            let answer = Browser::new().login(&site, &binh.email, password).await;
            assert_eq!(answer.seen(), (503, "server.not_ready"));
            assert!(set_cookies(&answer).is_empty());
            assert!(!answer.body.to_string().contains(&binh.email));
        }
        let log = wire::log_text();
        assert!(log.contains("/auth/login") || log.contains("sqlx::query"));
        for secret in [
            PASSWORD,
            WRONG,
            old.cookie(SESSION),
            other.cookie(SESSION),
            &device,
            &ticket,
            &binh.email,
            &ha.email,
        ] {
            assert!(!log.contains(secret), "{secret} is in the log");
        }
    }
}

mod sessions {
    use identity::api::{SessionToken, actor_from_session, testing};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use site::{Statements, base64url, token_bytes};
    use sqlx::Row;

    use super::*;

    #[tokio::test]
    async fn rotation_on_login() {
        let site = Site::new(false).await;
        let binh = site.person("binh").await;
        let mut browser = logged_in(&site, &binh.email).await;
        let other = logged_in(&site, &binh.email).await;
        let mut seen = vec![browser.cookie(SESSION).to_owned()];
        for _ in 0..3 {
            let old = browser.clone();
            assert!(!old.is_guest(&site).await);
            let answer = browser.login(&site, &binh.email, PASSWORD).await;
            assert_eq!(answer.seen(), (200, ""));
            let new = browser.cookie(SESSION).to_owned();
            assert!(!seen.contains(&new), "the token is a new one");
            seen.push(new);
            assert!(old.is_guest(&site).await, "the old token is dead");
            assert!(!browser.is_guest(&site).await);
            assert!(!other.is_guest(&site).await, "another browser stays");
            assert_eq!(site.sessions_of(binh.id).await, 2);
        }

        // A failed login ends nothing.
        let answer = browser.login(&site, &binh.email, WRONG).await;
        assert_eq!(answer.seen(), BAD);
        assert!(!browser.is_guest(&site).await);

        // A cookie that somebody else has chosen.
        let chosen = base64url(&[7; 32]);
        for value in [chosen.as_str(), "", "1", "%00", &"A".repeat(4_000)] {
            let mut victim = Browser::new().with(SESSION, value);
            let attacker = victim.clone();
            assert!(attacker.is_guest(&site).await, "{value:.10}");
            let answer = victim.login(&site, &binh.email, PASSWORD).await;
            assert_eq!(answer.seen(), (200, ""), "{value:.10}");
            assert_ne!(victim.cookie(SESSION), value);
            assert!(attacker.is_guest(&site).await, "{value:.10}");
        }

        // The database holds SHA-256 values, and none of them opens a session.
        let rows = sqlx::query("select token_hash, s::text as all from identity.sessions s")
            .fetch_all(&site.look)
            .await
            .unwrap();
        assert_eq!(rows.len(), 7);
        let own = Sha256::digest(token_bytes(browser.cookie(SESSION))).to_vec();
        let mut found = 0;
        for row in rows {
            let hash: Vec<u8> = row.get("token_hash");
            found += usize::from(hash == own);
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            for value in [base64url(&hash), hex, format!("\\x{}", base64url(&hash))] {
                let thief = Browser::new().with(SESSION, &value);
                assert!(thief.is_guest(&site).await, "{value}");
            }
            let all: String = row.get("all");
            for token in &seen {
                assert!(!all.contains(token.as_str()), "a token in {all}");
            }
        }
        assert_eq!(found, 1, "SHA-256 of the 32 bytes");

        // The address is kept as a network only.
        let mut visitor = Browser::at("203.0.113.77".parse().unwrap());
        visitor.login(&site, &binh.email, PASSWORD).await;
        let hash = Sha256::digest(token_bytes(visitor.cookie(SESSION))).to_vec();
        let (network, agent): (String, String) = sqlx::query_as(
            "select ip_prefix, user_agent from identity.sessions where token_hash = $1",
        )
        .bind(hash)
        .fetch_one(&site.look)
        .await
        .unwrap();
        assert_eq!((&*network, &*agent), ("203.0.113.0/24", "Acceptance/1.0"));

        lifetime(&site).await;
    }

    async fn lifetime(site: &Site) {
        let binh = site.person("binh").await;
        let (active, idle) = (
            logged_in(site, &binh.email).await,
            logged_in(site, &binh.email).await,
        );
        // Each of these requests is answered from the cache or not: the clock decides.
        assert!(!active.is_guest(site).await);
        assert!(!idle.is_guest(site).await);
        site.pass(30 * DAY);
        assert!(!active.is_guest(site).await, "30 days idle");
        site.pass(1);
        assert!(idle.is_guest(site).await, "30 days and a second idle");
        assert_eq!(idle.change(site).await.0, 401);
        assert!(!active.is_guest(site).await, "seen a second ago");
        for _ in 0..2 {
            site.pass(30 * DAY - 1);
            assert!(!active.is_guest(site).await, "used once a month");
        }
        site.pass(1);
        assert!(!active.is_guest(site).await, "90 days");
        site.pass(1);
        assert!(active.is_guest(site).await, "90 days and a second");
        assert_eq!(active.change(site).await.0, 401);

        // `last_seen_at` is written every 5 minutes, not with every request.
        let browser = logged_in(site, &binh.email).await;
        let start = site.now().as_offset();
        let seen = "select extract(epoch from max(last_seen_at) - $2)::bigint
             from identity.sessions where user_id = $1";
        for (pass, written) in [(299, 0), (1, 300), (299, 300), (1, 600)] {
            site.pass(pass);
            assert!(!browser.is_guest(site).await);
            let seconds: i64 = sqlx::query_scalar(seen)
                .bind(binh.id.as_uuid())
                .bind(start)
                .fetch_one(&site.look)
                .await
                .unwrap();
            assert_eq!(seconds, written, "{pass} s later");
        }
    }

    #[tokio::test]
    async fn cache_and_database() {
        let site = Site::new(false).await;
        let (binh, ha) = (site.person("binh").await, site.person("ha").await);
        let browser = Browser::new().with(SESSION, &site.session(binh.id, false).await);

        // Within 30 s the way to the handler needs no query.
        let statements = Statements::count(&site).await;
        assert!(!browser.is_guest(&site).await);
        assert!(statements.taken() > 0, "the first request asks");
        for _ in 0..20 {
            assert!(!browser.is_guest(&site).await);
            assert_eq!(browser.change(&site).await.0, 204);
        }
        assert_eq!(statements.taken(), 0, "queries of 40 requests");
        assert!(Browser::new().is_guest(&site).await);
        assert_eq!(statements.taken(), 0, "queries for a guest");
        drop(statements);

        // The facade for the other crates sees the same person as the session layer.
        let token = SessionToken(browser.cookie(SESSION).to_owned());
        let actor = actor_from_session(&site.state, &token).await.unwrap();
        assert_eq!(actor.and_then(|a| a.user_id()), Some(binh.id));
        for other in ["", "x", &base64url(&[9; 32])] {
            let token = SessionToken(other.to_owned());
            let actor = actor_from_session(&site.state, &token).await.unwrap();
            assert!(actor.is_none(), "{other:?}");
        }

        // `except` keeps one session, and only that one.
        let keep = Browser::new().with(SESSION, &site.session(binh.id, false).await);
        assert!(!keep.is_guest(&site).await);
        let token = SessionToken(keep.cookie(SESSION).to_owned());
        testing::revoke_all(&site.state, binh.id, Some(&token))
            .await
            .unwrap();
        assert!(browser.is_guest(&site).await);
        assert!(!keep.is_guest(&site).await);
        assert_eq!(site.sessions_of(binh.id).await, 1);

        // Another process ends the session of a member of staff.
        let staff = Browser::new().with(SESSION, &site.session(ha.id, true).await);
        let me = staff.who(&site).await;
        assert_eq!(me["roles"], json!(["staff", "staff-moderation"]));
        assert_eq!(me["mfa"], true);
        assert_eq!(staff.change(&site).await.0, 204);
        site.run("delete from identity.sessions where user_id = $1", ha.id)
            .await;
        assert_eq!(staff.change(&site).await, (401, "auth.required".to_owned()));

        // Suspended or banned: a guest, although the session is still there.
        for name in ["son", "tu"] {
            let person = site.person(name).await;
            let cookie = site.session(person.id, false).await;
            let browser = Browser::new().with(SESSION, &cookie);
            assert!(browser.is_guest(&site).await, "{name}");
            assert_eq!(browser.change(&site).await.0, 401, "{name}");
        }

        // Without a database nobody becomes a guest by accident.
        let lost = Browser::new().with(SESSION, &site.session(binh.id, false).await);
        site.state.db.pool().close().await;
        assert_eq!(
            lost.change(&site).await,
            (503, "server.not_ready".to_owned())
        );
        let answer = site.send(lost.request("GET", "/acc/who", None)).await;
        assert_eq!(answer.seen(), (503, "server.not_ready"));
        assert!(set_cookies(&answer).is_empty(), "it stays logged in");
        assert!(Browser::new().is_guest(&site).await, "no cookie, no query");
    }
}

mod bootstrap {
    use identity::api::{bootstrap_owner, reset_2fa};
    use kernel::UserId;

    use super::*;

    const EMAIL: &str = "An@Example.com";

    /// The number of accounts, credentials, roles of users, audit rows and events.
    async fn rows(site: &Site) -> Vec<i64> {
        sqlx::query_scalar(
            "select count(*) from identity.users
             union all select count(*) from identity.credentials
             union all select count(*) from identity.user_roles
             union all select count(*) from governance.audit_log
             union all select count(*) from identity.security_events",
        )
        .fetch_all(&site.look)
        .await
        .unwrap()
    }

    /// What the commands call. The commands themselves have their own test in `server`.
    #[tokio::test]
    async fn owner_and_reset() {
        let site = Site::new(false).await;
        let binh = site.person("binh").await;
        let before = rows(&site).await;
        for (email, password) in [
            (EMAIL, "xq7!v2k"),
            (EMAIL, "12345678"),
            ("an.example.com", PASSWORD),
            ("@example.com", PASSWORD),
            ("", PASSWORD),
            (binh.email.as_str(), PASSWORD),
        ] {
            let done = bootstrap_owner(&site.state, email, password).await;
            assert!(done.is_err(), "{email} {password}");
            assert_eq!(rows(&site).await, before, "{email} {password}");
        }
        bootstrap_owner(&site.state, EMAIL, PASSWORD).await.unwrap();
        let (id, email): (uuid::Uuid, String) = sqlx::query_as(
            "select u.id, u.email::text from identity.users u
             join identity.user_roles r on r.user_id = u.id
             join identity.roles k on k.id = r.role_id and k.key::text = 'admin'
             where u.is_owner and u.status = 'active' and u.email_verified_at is not null",
        )
        .fetch_one(&site.look)
        .await
        .expect("the owner");
        assert_eq!(email, EMAIL);
        let owner = UserId::from_uuid(id);
        let after = rows(&site).await;
        for email in [EMAIL, "phuc@example.com"] {
            let done = bootstrap_owner(&site.state, email, PASSWORD).await;
            assert!(done.is_err(), "a second owner, {email}");
            assert_eq!(rows(&site).await, after, "{email}");
        }
        let browser = logged_in(&site, "an@example.com").await;
        assert_eq!(browser.who(&site).await["owner"], true);

        // The way back for a lost phone.
        site.run(
            "update identity.users set totp_enabled_at = now(), totp_secret_enc = 'x',
                 mfa_key_id = '01020304', mfa_failures = 10, mfa_locked_at = now()
             where id = $1",
            owner,
        )
        .await;
        let before = site.picture(owner).await;
        let done = reset_2fa(&site.state, "nobody@example.com").await;
        assert!(done.is_err());
        assert_eq!(site.picture(owner).await, before);
        reset_2fa(&site.state, " AN@example.com ").await.unwrap();
        assert_eq!(site.sessions_of(owner).await, 0);
        let clean = "select count(*) from identity.users where id = $1
             and totp_enabled_at is null and totp_secret_enc is null and mfa_key_id is null
             and mfa_failures = 0 and mfa_locked_at is null";
        assert_eq!(site.count(clean, owner).await, 1);
        let event = "select count(*) from identity.security_events
             where user_id = $1 and kind = 'mfa_reset'";
        assert_eq!(site.count(event, owner).await, 1);
        let audit: Vec<(String, String, String)> = sqlx::query_as(
            "select action, target_type, target_id from governance.audit_log order by id",
        )
        .fetch_all(&site.look)
        .await
        .unwrap();
        let row = |action: &str| (action.to_owned(), "user".to_owned(), id.to_string());
        assert_eq!(audit, [row("admin.bootstrap"), row("admin.reset_2fa")]);
    }
}
