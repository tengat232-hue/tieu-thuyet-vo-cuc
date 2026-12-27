//! Acceptance tests for ID-01: throttling, passwords, sessions and what a login answers.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/id01_site.rs"]
mod site;
#[path = "support/id01_wire.rs"]
mod wire;

use site::{Browser, DAY, DEVICE, PASSWORD, SESSION, Site, WRONG, logged_in, set_cookies};
use wire::Answer;

const BAD: (u16, &str) = (401, "auth.bad_credentials");
const LATER: (u16, &str) = (429, "request.rate_limited");
const CAPTCHA: (u16, &str) = (403, "auth.captcha_required");

fn wait(answer: &Answer) -> u64 {
    answer
        .header("retry-after")
        .expect("Retry-After")
        .parse()
        .expect("whole seconds")
}

mod throttle {
    use std::net::IpAddr;

    use axum::extract::ConnectInfo;
    use identity::testing;
    use serde_json::json;
    use site::altered;

    use super::*;

    /// ALGORITHMS-R1 section 5, limit A, written out.
    const TABLE: [u64; 12] = [0, 0, 0, 0, 30, 60, 120, 240, 480, 900, 900, 900];

    fn delay(failures: usize) -> u64 {
        TABLE[failures.min(12) - 1]
    }

    /// Fails and says how many seconds the next try has to wait.
    async fn fail(site: &Site, browser: &mut Browser, email: &str, failures: usize) -> u64 {
        let answer = browser.login(site, email, WRONG).await;
        assert_eq!(answer.seen(), BAD, "failure {failures} of {email}");
        delay(failures)
    }

    async fn too_early(site: &Site, browser: &mut Browser, email: &str, left: u64) {
        // The right password says no more than a wrong one.
        let answer = browser.login(site, email, PASSWORD).await;
        assert_eq!(answer.seen(), LATER, "{left} s too early");
        assert_eq!(wait(&answer), left);
        assert!(set_cookies(&answer).is_empty());
    }

    #[tokio::test]
    async fn delays_match_table() {
        {
            let site = Site::new(false).await;
            let binh = site.person("binh").await;
            let unknown = format!("nobody.{}", binh.email);
            for email in [&binh.email, &unknown] {
                let mut browser = Browser::new();
                for failures in 1..=12 {
                    let seconds = fail(&site, &mut browser, email, failures).await;
                    if seconds > 0 {
                        too_early(&site, &mut browser, email, seconds).await;
                        site.pass(seconds - 1);
                        too_early(&site, &mut browser, email, 1).await;
                        site.pass(1);
                    }
                }
            }

            // The address comes from nginx, and an IPv6 network of 64 bits is one address.
            let mai = site.person("mai").await;
            let ip = |text: &str| text.parse::<IpAddr>().unwrap();
            for i in 1..=5 {
                let mut browser = Browser::at(ip(&format!("2001:db8:7:7::{i}")));
                fail(&site, &mut browser, &mai.email, i).await;
            }
            let mut same = Browser::at(ip("2001:db8:7:7:ffff::1"));
            too_early(&site, &mut same, &mai.email, 30).await;
            let mut other = Browser::at(ip("2001:db8:7:8::1"));
            fail(&site, &mut other, &mai.email, 1).await;

            // Somebody who does not come through nginx cannot choose an address.
            let chi = site.person("chi").await;
            let body = json!({ "email": chi.email, "password": WRONG });
            for i in 1..=6 {
                let browser = Browser::new();
                let mut request = browser.request("POST", "/auth/login", Some(&body));
                let peer = std::net::SocketAddr::from(([198, 51, 100, 77], 9));
                request.extensions_mut().insert(ConnectInfo(peer));
                request.headers_mut().insert(
                    "x-forwarded-for",
                    browser.address.to_string().parse().unwrap(),
                );
                let answer = site.send(request).await;
                assert_eq!(answer.seen(), if i <= 5 { BAD } else { LATER }, "try {i}");
            }

            // A success clears the counter of this address only.
            let dung = site.person("dung").await;
            let (mut one, mut two) = (Browser::new(), Browser::new());
            for i in 1..=5 {
                fail(&site, &mut one, &dung.email, i).await;
                fail(&site, &mut two, &dung.email, i).await;
            }
            site.pass(30);
            let answer = one.login(&site, &dung.email, PASSWORD).await;
            assert_eq!(answer.seen(), (200, ""));
            one.cookies.remove(DEVICE);
            for i in 1..=5 {
                fail(&site, &mut one, &dung.email, i).await;
            }
            too_early(&site, &mut one, &dung.email, 30).await;
            fail(&site, &mut two, &dung.email, 6).await;
            too_early(&site, &mut two, &dung.email, 60).await;
        }
        a_day_without_a_pause().await;
        captcha().await;
    }

    async fn a_day_without_a_pause() {
        let site = Site::new(false).await;
        let binh = site.person("binh").await;
        let mut browser = Browser::new();
        let (mut second, mut guesses) = (0, 0);
        while second < DAY {
            guesses += 1;
            let seconds = fail(&site, &mut browser, &binh.email, guesses).await;
            if seconds > 0 {
                site.pass(seconds - 1);
                too_early(&site, &mut browser, &binh.email, 1).await;
                site.pass(1);
            }
            second += seconds;
        }
        assert_eq!(guesses, 104, "guesses on one day from one address");
    }

    async fn captcha() {
        let site = Site::new(true).await;
        let binh = site.person("binh").await;
        let unknown = format!("nobody.{}", binh.email);
        for email in [&unknown, &binh.email] {
            let mut browser = Browser::new();
            for i in 1..=3 {
                fail(&site, &mut browser, email, i).await;
            }
            for bad in [None, Some("bad"), Some("down")] {
                let answer = browser.login_with(&site, email, PASSWORD, bad).await;
                assert_eq!(answer.seen(), CAPTCHA, "{email} with {bad:?}");
                assert!(set_cookies(&answer).is_empty());
            }
            // It is about the account, not about the address.
            let answer = Browser::new().login(&site, email, PASSWORD).await;
            assert_eq!(answer.seen(), CAPTCHA, "{email} from somewhere else");
            // The failed captchas were no failures: two tries are left.
            for i in 4..=5 {
                let answer = browser.login_with(&site, email, WRONG, Some("good")).await;
                assert_eq!(answer.seen(), BAD, "failure {i} of {email}");
            }
            let answer = browser
                .login_with(&site, email, PASSWORD, Some("good"))
                .await;
            assert_eq!((answer.seen(), wait(&answer)), (LATER, 30), "{email}");
        }
        let mut phone = Browser::new();
        let answer = phone
            .login_with(&site, &binh.email, PASSWORD, Some("good"))
            .await;
        assert_eq!(answer.seen(), (200, ""));
        let answer = phone.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""), "a known device needs no captcha");
        let answer = Browser::new().login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), CAPTCHA, "everybody else still does");

        // An hour after the last failure it is over.
        site.pass(3_601);
        let answer = Browser::new().login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""));
    }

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
            let guesses = browsers
                .iter()
                .map(|b| site.send(b.request("POST", "/auth/login", Some(&body))));
            let answers = futures::future::join_all(guesses).await;
            let reached = answers.iter().filter(|a| a.seen() == BAD).count();
            let refused = answers.iter().filter(|a| a.seen() == LATER).count();
            assert_eq!((reached, refused), (free, browsers.len() - free), "{what}");
        }
    }

    #[tokio::test]
    async fn known_device_survives_attack() {
        let site = Site::new(false).await;
        let (binh, mai) = (site.person("binh").await, site.person("mai").await);
        let mut phone = logged_in(&site, &binh.email).await;
        let mut strangers: Vec<Browser> = (0..1_000).map(|_| Browser::new()).collect();
        let (mut reached, mut next) = (0, 0);
        // 25 rounds an hour, 10 guesses each: every address comes back about every 4 hours.
        for hour in 0..24 {
            for round in 0..25 {
                for _ in 0..10 {
                    let stranger = &mut strangers[next % 1_000];
                    next += 1;
                    let answer = stranger.login(&site, &binh.email, WRONG).await;
                    if answer.seen() == BAD {
                        reached += 1;
                    } else {
                        assert_eq!(answer.seen(), LATER, "hour {hour}");
                        assert!((1..=3_600).contains(&wait(&answer)), "hour {hour}");
                    }
                }
                if round == 12 {
                    let answer = phone.login(&site, &binh.email, PASSWORD).await;
                    assert_eq!(answer.seen(), (200, ""), "binh in hour {hour}");
                    let answer = Browser::new().login(&site, &mai.email, PASSWORD).await;
                    assert_eq!(answer.seen(), (200, ""), "mai in hour {hour}");
                }
                site.pass(144);
            }
            assert!(reached <= 20 * (hour + 1), "{reached} after hour {hour}");
        }
        assert!((440..=480).contains(&reached), "{reached} guesses");

        // Exactly 20 failures in an hour, also for an address that nobody has.
        for email in [mai.email.clone(), format!("nobody.{}", mai.email)] {
            for i in 1..=21 {
                let answer = Browser::new().login(&site, &email, WRONG).await;
                assert_eq!(answer.seen(), if i <= 20 { BAD } else { LATER }, "try {i}");
            }
        }

        // From here on the account of binh takes no guesses from strangers.
        for _ in 0..20 {
            Browser::new().login(&site, &binh.email, WRONG).await;
        }
        let refused = |device: Option<String>, password: &'static str, what: String| {
            let site = &site;
            let email = &binh.email;
            async move {
                let mut browser = Browser::new();
                if let Some(device) = &device {
                    browser = browser.with(DEVICE, device);
                }
                let answer = browser.login(site, email, password).await;
                assert_eq!(answer.seen(), LATER, "{what}");
                assert!(set_cookies(&answer).is_empty(), "{what}");
            }
        };
        refused(None, PASSWORD, "a new device".to_owned()).await;
        // It is the cookie that counts, not the address.
        let known = phone.cookie(DEVICE).to_owned();
        let mut moved = Browser::new().with(DEVICE, &known);
        let answer = moved.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""));

        let of_mai = {
            // Strangers have used up her account as well, so this proves that it is right.
            let mut browser = Browser::new();
            let cookie = testing::device_cookie(&site.state, mai.id).await.unwrap();
            browser = browser.with(DEVICE, &cookie);
            let answer = browser.login(&site, &mai.email, PASSWORD).await;
            assert_eq!(answer.seen(), (200, ""), "her cookie is right for her");
            browser.cookie(DEVICE).to_owned()
        };
        refused(Some(of_mai), PASSWORD, "the device of mai".to_owned()).await;
        refused(Some(String::new()), PASSWORD, "an empty cookie".to_owned()).await;
        for place in 0..known.len() {
            let what = format!("character {place} of the cookie");
            refused(Some(altered(&known, place)), PASSWORD, what).await;
        }

        // A ticket is no device, and a device is no ticket.
        site.run(
            "update identity.users set totp_enabled_at = now() where id = $1",
            binh.id,
        )
        .await;
        let answer = phone.login(&site, &binh.email, PASSWORD).await;
        let ticket = answer.body["mfaTicket"].as_str().expect("a ticket");
        assert_eq!(
            testing::ticket_user(&site.state, ticket, phone.address),
            Some(binh.id)
        );
        assert_eq!(
            testing::ticket_user(&site.state, &known, phone.address),
            None
        );
        refused(Some(ticket.to_owned()), PASSWORD, "a ticket".to_owned()).await;

        // A new password forgets every device but the one that gets the new cookie.
        site.run(
            "update identity.users set totp_enabled_at = null, mfa_failures = 10,
                 mfa_locked_at = now() where id = $1",
            binh.id,
        )
        .await;
        const NEXT: &str = "một mật khẩu mới";
        let mut conn = site.state.db.pool().acquire().await.unwrap();
        testing::set_password(&mut conn, binh.id, NEXT)
            .await
            .unwrap();
        drop(conn);
        let grown = "select count(*) from identity.users where id = $1 and password_version = 2
             and mfa_failures = 0 and mfa_locked_at is null";
        assert_eq!(site.count(grown, binh.id).await, 1);
        refused(Some(known), NEXT, "a device from before".to_owned()).await;
        let cookie = testing::device_cookie(&site.state, binh.id).await.unwrap();
        let mut browser = Browser::new().with(DEVICE, &cookie);
        let answer = browser.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), BAD, "the old password");
        let answer = browser.login(&site, &binh.email, NEXT).await;
        assert_eq!(answer.seen(), (200, ""));
    }
}

mod password {
    use identity::testing::set_password;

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

    use identity::testing;
    use kernel::Timestamp;
    use serde_json::{Value, json};
    use site::{CSRF, LOGGED_IN, altered};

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
    use std::time::{Duration, Instant};

    use identity::api::SessionToken;
    use identity::testing;
    use kernel::{Actor, RoleKey, UserId};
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

    /// Lets every reader of the roles wait in the middle of its statement: it has already
    /// decided which rows it sees. Whoever holds the lock 4711 opens and closes the gate.
    async fn build_gate(site: &Site) {
        sqlx::raw_sql(
            "alter table identity.user_roles rename to user_roles_behind;
             create function identity.gate() returns boolean language plpgsql volatile as $$
             begin
                 perform pg_advisory_lock_shared(4711);
                 perform pg_advisory_unlock_shared(4711);
                 return true;
             end $$;
             create view identity.user_roles as
                 select * from identity.user_roles_behind where identity.gate();
             grant select on identity.user_roles to vocuc_app;
             grant execute on function identity.gate() to vocuc_app",
        )
        .execute(&site.look)
        .await
        .expect("build the gate");
    }

    /// Waits until this many statements of the application wait for a lock.
    async fn until_waiting(site: &Site, count: i64) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "select count(*) from pg_stat_activity
                 where datname = current_database() and wait_event_type = 'Lock'",
            )
            .fetch_one(&site.look)
            .await
            .unwrap();
            if waiting == count {
                return;
            }
            assert!(Instant::now() < deadline, "{waiting} instead of {count}");
            // pack-lint: allow-sleep polling with a deadline
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn actor(user: UserId) -> Actor {
        Actor::User {
            id: user,
            roles: vec![RoleKey("reader".to_owned())],
            capabilities: wire::capabilities("library.manage").into_iter().collect(),
            verified: true,
            mfa_at: None,
            is_owner: false,
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Change {
        Logout,
        EndOne,
        EndAll,
        NewRole,
    }

    /// Returns when the change is done.
    async fn apply(site: &Site, browser: &Browser, user: UserId, change: Change) {
        let token = SessionToken(browser.cookie(SESSION).to_owned());
        match change {
            Change::Logout => {
                // The session layer leaves an actor alone that is already there, so this
                // request does not wait for the loader.
                let mut request = browser.request("POST", "/auth/logout", None);
                request.extensions_mut().insert(actor(user));
                let answer = site.send(request).await;
                assert_eq!(answer.seen(), (204, ""));
            }
            Change::EndOne => testing::revoke(&site.state, &token).await.unwrap(),
            Change::EndAll => testing::revoke_all(&site.state, user, None).await.unwrap(),
            Change::NewRole => {
                sqlx::query(
                    "insert into identity.user_roles_behind (user_id, role_id)
                     select $1, id from identity.roles where key::text = 'author'",
                )
                .bind(user.as_uuid())
                .execute(&site.look)
                .await
                .unwrap();
                testing::forget_user(user);
            }
        }
    }

    async fn assert_new_state(site: &Site, browser: &Browser, change: Change, what: &str) {
        for _ in 0..2 {
            let me = browser.who(site).await;
            if let Change::NewRole = change {
                assert_eq!(me["roles"], json!(["author", "reader"]), "{what}");
                assert_eq!(me["mayWrite"], true, "{what}");
            } else {
                assert_eq!(me, json!({ "guest": true }), "{what}");
            }
        }
    }

    #[tokio::test]
    async fn logout_beats_late_loader() {
        let site = Site::new(false).await;
        // The gate waits for a lock of the test, so each round is the same race.
        let people = {
            let mut people = Vec::new();
            for _ in 0..50 {
                people.push(site.person("binh").await.id);
            }
            people
        };
        build_gate(&site).await;
        for change in [
            Change::Logout,
            Change::EndOne,
            Change::EndAll,
            Change::NewRole,
        ] {
            for (round, user) in people.iter().copied().enumerate() {
                let what = format!("{change:?}, round {round}");
                sqlx::query(
                    "delete from identity.user_roles_behind where user_id = $1 and role_id <> 1",
                )
                .bind(user.as_uuid())
                .execute(&site.look)
                .await
                .unwrap();
                testing::forget_user(user);

                // A loader that has read the old rows and comes back after the change.
                let mut browser = Browser::new();
                browser = browser.with(SESSION, &site.session(user, false).await);
                let mut gate = site.look.acquire().await.unwrap();
                sqlx::query("select pg_advisory_lock(4711)")
                    .execute(&mut *gate)
                    .await
                    .unwrap();
                let request = browser.request("GET", "/acc/who", None);
                let late = tokio::spawn(wire::answer(site.router.clone(), request));
                until_waiting(&site, 1).await;
                apply(&site, &browser, user, change).await;
                sqlx::query("select pg_advisory_unlock(4711)")
                    .execute(&mut *gate)
                    .await
                    .unwrap();
                drop(gate);
                assert_eq!(late.await.unwrap().status, 200, "{what}");
                assert_new_state(&site, &browser, change, &what).await;
            }
        }
        removed_after_the_commit(&site, &people).await;
    }

    /// A loader between the removal of the row and its commit still sees the session. So the
    /// cache must be told after the commit.
    async fn removed_after_the_commit(site: &Site, people: &[UserId]) {
        for (round, user) in people.iter().copied().enumerate() {
            for change in [Change::Logout, Change::EndOne, Change::EndAll] {
                let what = format!("{change:?} before the commit, round {round}");
                let cookie = site.session(user, false).await;
                let browser = Browser::new().with(SESSION, &cookie);
                let mut holder = site.look.begin().await.unwrap();
                sqlx::query("select 1 from identity.sessions where user_id = $1 for update")
                    .bind(user.as_uuid())
                    .execute(&mut *holder)
                    .await
                    .unwrap();
                let ending = apply(site, &browser, user, change);
                let reading = async {
                    until_waiting(site, 1).await;
                    // Whoever this request sees: it must not come back after the change.
                    let _ = browser.who(site).await;
                    holder.rollback().await.unwrap();
                };
                tokio::join!(ending, reading);
                assert_new_state(site, &browser, change, &what).await;
            }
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

        // The limits see who is logged in: 30 changes of one account, from 31 addresses.
        let mai = site.person("mai").await;
        let cookie = site.session(mai.id, false).await;
        for i in 1..=31 {
            let moved = Browser::new().with(SESSION, &cookie);
            let (status, code) = moved.change(&site).await;
            let expected = if i <= 30 { (204, "") } else { LATER };
            assert_eq!((status, code.as_str()), expected, "change {i}");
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
