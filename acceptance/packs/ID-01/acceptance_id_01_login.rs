//! Acceptance tests for ID-01: throttling, passwords, sessions and what a login answers.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

#[path = "support/pl02_server.rs"]
mod pl02;
#[path = "support/id01_site.rs"]
mod site;

use pl02::Answer;
use site::{Browser, DAY, DEVICE, PASSWORD, SESSION, Site, WRONG, logged_in, set_cookies};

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
            // Her account is full as well, so she comes back after the hour, on a new site.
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
        let stored: String = sqlx::query_scalar(
            "select password_hash from identity.credentials where user_id = $1",
        )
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
