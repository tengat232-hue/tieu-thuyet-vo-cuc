//! Acceptance tests for ID-01: the limits over a day, and the races between a change and a loader.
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

    use identity::api::testing;
    use site::{altered, altered_twice};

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
            // Without the session, whose account has a limit of its own in the class `auth`.
            one.cookies.remove(SESSION);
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

        // Both limits refuse: the longer wait is the honest answer.
        let chi = site.person("chi").await;
        let mut both = Browser::new();
        for i in 1..=20 {
            let mut other = Browser::new();
            let browser = if i <= 5 { &mut both } else { &mut other };
            let answer = browser.login(&site, &chi.email, WRONG).await;
            assert_eq!(answer.seen(), BAD, "try {i}");
        }
        let answer = both.login(&site, &chi.email, WRONG).await;
        assert_eq!((answer.seen(), wait(&answer)), (LATER, 3_600));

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
        for place in 0..known.len() - 1 {
            let what = format!("characters {place} and the next one");
            refused(Some(altered_twice(&known, place)), PASSWORD, what).await;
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

mod sessions {
    use std::time::{Duration, Instant};

    use identity::api::{SessionToken, testing};
    use kernel::{Actor, RoleKey, UserId};
    use serde_json::json;

    use super::*;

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
}
