//! ID-03: codes of the second factor, recovery codes, and what a password alone never opens.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::collections::BTreeSet;

use axum::http::Request;
use identity::api::reset_2fa;
use identity::api::testing::set_password;
use kernel::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;

use crate::site::{
    ALERT, Account, Answer, Browser, LIMIT, MAIL, PASSWORD, SESSION, Site, WRONG, answer, at,
    code_at, decrypt, encrypt, from_base32, hex, key_id,
};

const INVALID: (u16, &str) = (403, "auth.mfa_invalid");
const LOCKED: (u16, &str) = (403, "auth.mfa_locked");
const NEEDED: (u16, &str) = (403, "auth.mfa_required");
const OK: (u16, &str) = (204, "");
const LATER: (u16, &str) = (429, "request.rate_limited");
const NO_TICKET: (u16, &str) = (401, "auth.token_invalid");
const BAD: (u16, &str) = (401, "auth.bad_credentials");

const FAILURES: &str = "select mfa_failures::bigint from identity.users where id = $1";
const CODES: &str = "select count(*) from identity.recovery_codes where user_id = $1";
/// Only for the test: everybody may try again, and may use every step again but the last one.
const OPEN: &str = "update identity.users set mfa_failures = 0, mfa_locked_at = null where id = $1";

async fn reauth(site: &Site, browser: &mut Browser, code: &str) -> Answer {
    let body = json!({ "code": code });
    browser.post(site, "/auth/reauth", body).await
}

/// All requests at the same moment. It ends within a time limit, also when requests block
/// each other.
async fn together(site: &Site, requests: Vec<Request<axum::body::Body>>) -> Vec<Answer> {
    let mut running = JoinSet::new();
    for request in requests {
        running.spawn(answer(site.router.clone(), request));
    }
    tokio::time::timeout(LIMIT, running.join_all())
        .await
        .expect("no request waits for another one for ever")
}

fn how_many(answers: &[Answer], seen: (u16, &str)) -> usize {
    answers.iter().filter(|a| a.seen() == seen).count()
}

/// A code that is wrong now, in the last steps and in the next ones.
fn wrong_code(site: &Site, account: &Account) -> String {
    let step = site.step();
    let near: Vec<String> = (step - 3..=step + 3)
        .map(|s| code_at(&account.secret, s))
        .collect();
    (0..10)
        .map(|n| format!("{n}{n}{n}{n}{n}{n}"))
        .find(|code| !near.contains(code))
        .expect("seven codes cannot be ten")
}

/// The code of an earlier step, unless it happens to be right now as well.
fn old_code(site: &Site, account: &Account, ago: u64) -> String {
    let code = code_at(&account.secret, site.step() - ago);
    let now = (site.step() - 1..=site.step() + 1).any(|s| code_at(&account.secret, s) == code);
    if now { wrong_code(site, account) } else { code }
}

/// Setup and the first code. Answers with the account that knows its secret, and the codes.
async fn enroll(site: &Site, browser: &mut Browser, account: &Account) -> (Account, Vec<String>) {
    let body = json!({ "password": PASSWORD });
    let setup = browser.post(site, "/me/2fa/setup", body).await;
    assert_eq!(setup.seen(), (200, ""), "{}", setup.body);
    let text = setup.body["secret"].as_str().expect("the secret");
    let uri = setup.body["uri"].as_str().expect("the address");
    assert!(uri.starts_with("otpauth://totp/"), "{uri}");
    assert!(uri.contains(&format!("secret={text}")), "{uri}");
    assert!(uri.contains("issuer="), "{uri}");
    let mut account = account.clone();
    account.secret = from_base32(text).try_into().expect("20 bytes");
    let body = json!({ "code": site.code(&account) });
    let enabled = browser.post(site, "/me/2fa/enable", body).await;
    assert_eq!(enabled.seen(), (200, ""), "{}", enabled.body);
    let codes: Vec<String> = serde_json::from_value(enabled.body["recoveryCodes"].clone())
        .expect("a list of recovery codes");
    (account, codes)
}

#[tokio::test]
async fn rfc6238_vectors() {
    let site = Site::starting(at("1970-01-01T00:00:59Z")).await;
    let mut binh = site.person("binh").await;
    binh.secret = *b"12345678901234567890";
    site.second_factor(&binh).await;
    #[rustfmt::skip]
    let vectors = [
        (59_u64, "287082"),
        (1_111_111_109, "081804"),
        (1_111_111_111, "050471"),
        (1_234_567_890, "005924"),
        (2_000_000_000, "279037"),
        (20_000_000_000, "353130"),
    ];
    for (time, code) in vectors {
        let now = u64::try_from(site.now().as_offset().unix_timestamp()).expect("after 1970");
        site.pass(time - now);
        assert_eq!(code_at(&binh.secret, time / 30), code, "the test itself");
        let mut browser = site.browser(&binh, false).await;
        // Without its zero in front it is another text, and no code. This comes first: later
        // the step is used up, and every text would be refused.
        let short = code.trim_start_matches('0');
        if short != code {
            let answer = reauth(&site, &mut browser, short).await;
            assert_eq!(answer.seen(), INVALID, "{short} at {time}");
        }
        let answer = reauth(&site, &mut browser, code).await;
        assert_eq!(answer.seen(), OK, "{code} at {time}");
        assert_eq!(browser.who(&site).await["mfa"], true, "{code}");
        site.run(OPEN, &binh).await;
    }
}

/// Each step is tried at its first and its last second.
#[tokio::test]
async fn window_is_three_steps() {
    let site = Site::new().await;
    for second in [0, 29] {
        for (away, right) in [(-2, false), (-1, true), (0, true), (1, true), (2, false)] {
            let mai = site.person("mai").await;
            site.second_factor(&mai).await;
            let mut browser = site.browser(&mai, false).await;
            let step = site.step().checked_add_signed(away).expect("a step");
            site.pass(second);
            let seen = reauth(&site, &mut browser, &code_at(&mai.secret, step)).await;
            let expected = if right { OK } else { INVALID };
            assert_eq!(seen.seen(), expected, "{away} steps, second {second}");
            assert_eq!(browser.who(&site).await["mfa"], right, "{away} steps");
            site.pass(30 - second);
        }
    }
}

#[tokio::test]
async fn replay_refused_in_parallel() {
    let site = Site::new().await;
    let khoa = site.person("khoa").await;
    let cookie = site.browser(&khoa, false).await;
    for round in 0..50 {
        site.pass(90);
        site.run(OPEN, &khoa).await;
        let body = json!({ "code": site.code(&khoa) });
        let requests = (0..20)
            .map(|_| cookie.elsewhere().request("POST", "/auth/reauth", &body))
            .collect();
        let answers = together(&site, requests).await;
        assert_eq!(how_many(&answers, OK), 1, "round {round}");
        let refused = how_many(&answers, INVALID) + how_many(&answers, LOCKED);
        assert_eq!(refused, 19, "round {round}");
    }

    // The step before the last accepted one is over, the next one is not.
    site.pass(90);
    site.run(OPEN, &khoa).await;
    let step = site.step();
    for (what, step, expected) in [
        ("this step", step, OK),
        ("the same again", step, INVALID),
        ("the one before", step - 1, INVALID),
        ("the next", step + 1, OK),
        ("this step after the next", step, INVALID),
    ] {
        let code = code_at(&khoa.secret, step);
        let seen = reauth(&site, &mut cookie.elsewhere(), &code).await;
        assert_eq!(seen.seen(), expected, "{what}");
    }

    recovery_codes(&site).await;
    foreign_secret(&site).await;
    limit_of_one_network(&site).await;
}

/// Ten codes, each good for one time, in whatever form somebody types them.
async fn recovery_codes(site: &Site) {
    for round in 0..5 {
        let mai = site.person("mai").await;
        let mut browser = site.browser(&mai, false).await;
        let (mai, codes) = enroll(site, &mut browser, &mai).await;
        let different: BTreeSet<&String> = codes.iter().collect();
        assert_eq!((codes.len(), different.len()), (10, 10));
        for code in &codes {
            assert_eq!((code.len(), from_base32(code).len()), (16, 10), "80 bits");
        }
        nothing_readable(site, &mai, &codes).await;
        assert_eq!(site.count(CODES, &mai).await, 10);
        for code in &codes {
            let stored: bool = sqlx::query_scalar(
                "select exists (select from identity.recovery_codes
                     where user_id = $1 and code_hash = $2 and used_at is null)",
            )
            .bind(mai.id.as_uuid())
            .bind(Sha256::digest(from_base32(code)).to_vec())
            .fetch_one(&site.look)
            .await
            .expect("look for the code");
            assert!(stored, "the SHA-256 of the 10 bytes");
        }
        for (n, code) in codes.iter().enumerate() {
            site.run(OPEN, &mai).await;
            let typed = match n % 3 {
                0 => code.clone(),
                1 => code.to_lowercase(),
                _ => format!(" {}-{} {} ", &code[..4], &code[4..8], &code[8..]),
            };
            let body = json!({ "code": typed });
            let requests = (0..20)
                .map(|_| browser.elsewhere().request("POST", "/auth/reauth", &body))
                .collect();
            let answers = together(site, requests).await;
            assert_eq!(how_many(&answers, OK), 1, "round {round}, code {n}");
        }
        // A code of somebody else is none.
        let khoa = site.person("khoa").await;
        let mut other = site.browser(&khoa, false).await;
        let seen = reauth(site, &mut other, &codes[0]).await;
        assert_eq!(seen.seen(), INVALID);
    }
}

/// Neither the secret nor a recovery code can be read in the database.
async fn nothing_readable(site: &Site, account: &Account, codes: &[String]) {
    let mut tx = site.look.begin().await.expect("a transaction");
    sqlx::query("set local xmlbinary = 'hex'")
        .execute(&mut *tx)
        .await
        .expect("bytes as hex");
    let all: String = sqlx::query_scalar(
        "select string_agg(query_to_xml(format('select * from %I.%I', table_schema, table_name),
                 true, false, '')::text, ' ')
         from information_schema.tables where table_schema in ('identity', 'platform')
             and table_type = 'BASE TABLE'",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("read all tables");
    let all = all.to_uppercase();
    assert!(
        all.contains(&account.handle.to_uppercase()),
        "reads nothing"
    );
    assert!(!all.contains(&hex(&account.secret).to_uppercase()));
    for code in codes {
        assert!(!all.contains(code.as_str()), "a recovery code is readable");
        let bytes = hex(&from_base32(code)).to_uppercase();
        assert!(!all.contains(&bytes), "a recovery code is readable");
    }
}

/// The encryption is bound to the user, so a copied row opens nothing.
async fn foreign_secret(site: &Site) {
    let (khoa, vy) = (site.person("khoa").await, site.person("vy").await);
    let mut browser = site.browser(&vy, false).await;
    let copied = Account {
        secret: khoa.secret,
        ..vy.clone()
    };
    // First the good case: the same secret, stored for `vy`, does open.
    site.second_factor(&copied).await;
    let good = reauth(site, &mut browser, &site.code(&khoa)).await;
    assert_eq!(good.seen(), OK);
    site.pass(90);
    sqlx::query("update identity.users set totp_secret_enc = $2 where id = $1")
        .bind(vy.id.as_uuid())
        .bind(encrypt(&khoa.secret, khoa.id))
        .execute(&site.look)
        .await
        .expect("copy the secret");
    let mut browser = site.browser(&vy, false).await;
    let seen = reauth(site, &mut browser, &site.code(&khoa)).await;
    assert_eq!(seen.seen(), INVALID);
    assert_eq!(browser.who(site).await["mfa"], false);
}

/// Limit A of ALGORITHMS-R1 section 5: five free failures, then 30 seconds. What it refuses
/// is no try.
async fn limit_of_one_network(site: &Site) {
    let mai = site.person("mai").await;
    site.second_factor(&mai).await;
    let mut browser = site.browser(&mai, false).await;
    let wrong = wrong_code(site, &mai);
    for n in 1..=5 {
        let seen = reauth(site, &mut browser, &wrong).await;
        assert_eq!(seen.seen(), INVALID, "failure {n}");
    }
    let refused = reauth(site, &mut browser, &site.code(&mai)).await;
    assert_eq!(refused.seen(), LATER);
    assert_eq!(refused.headers["retry-after"], "30");
    assert_eq!(site.count(FAILURES, &mai).await, 5, "a refusal is no try");
    // A right password does not buy new tries.
    let mut login = Browser {
        address: browser.address,
        ..Browser::new()
    };
    let ticket = login.ticket(site, &mai).await;
    let body = json!({ "mfaTicket": ticket, "code": site.code(&mai) });
    let seen = login.post(site, "/auth/login/2fa", body).await;
    assert_eq!(seen.seen(), LATER);
    // Another network is free, and 30 seconds later this one too.
    let mut other = browser.elsewhere();
    assert_eq!(reauth(site, &mut other, &wrong).await.seen(), INVALID);
    site.pass(29);
    let early = reauth(site, &mut browser, &site.code(&mai)).await;
    assert_eq!(early.seen(), LATER);
    site.pass(1);
    let right = reauth(site, &mut browser, &site.code(&mai)).await;
    assert_eq!(right.seen(), OK);
    assert_eq!(site.count(FAILURES, &mai).await, 0, "a right code clears");
}

/// Setup, the first code, switching off. A stolen session alone does nothing of it.
#[tokio::test]
async fn setup_and_disable() {
    let site = Site::new().await;
    let mai = site.person("mai").await;
    let mut browser = site.browser(&mai, false).await;
    let before = site.picture(&mai).await;
    for (what, body, expected) in [
        ("a wrong password", json!({ "password": WRONG }), BAD),
        ("an empty one", json!({ "password": "" }), BAD),
    ] {
        let seen = browser.post(&site, "/me/2fa/setup", body).await;
        assert_eq!(seen.seen(), expected, "{what}");
        assert_eq!(site.picture(&mai).await, before, "{what}");
    }
    let code = json!({ "code": "000000" });
    let seen = browser.post(&site, "/me/2fa/enable", code.clone()).await;
    assert_eq!(seen.seen(), (409, "auth.mfa_not_set_up"));

    // Until the first right code nothing is active: a login needs no code.
    let setup = json!({ "password": PASSWORD });
    let mut nonces = BTreeSet::new();
    let mut secrets = BTreeSet::new();
    for _ in 0..4 {
        let seen = browser.post(&site, "/me/2fa/setup", setup.clone()).await;
        assert_eq!(seen.seen(), (200, ""), "{}", seen.body);
        let (stored, key): (Vec<u8>, String) = sqlx::query_as(
            "select totp_secret_enc, mfa_key_id from identity.users
             where id = $1 and totp_enabled_at is null",
        )
        .bind(mai.id.as_uuid())
        .fetch_one(&site.look)
        .await
        .expect("a secret that is not active");
        assert_eq!((stored.len(), key), (12 + 20 + 16, key_id()));
        let secret = decrypt(&stored, mai.id).expect("bound to this user");
        let shown = seen.body["secret"].as_str().expect("the secret");
        assert_eq!(secret, from_base32(shown));
        nonces.insert(stored[..12].to_vec());
        secrets.insert(secret);
    }
    assert_eq!((nonces.len(), secrets.len()), (4, 4), "all are different");
    let seen = Browser::new().login(&site, &mai).await;
    assert_eq!(seen.body["mfaRequired"], false);
    let wrong = browser.post(&site, "/me/2fa/enable", code).await;
    assert_eq!(wrong.seen(), INVALID);
    assert_eq!(site.events(&mai, "mfa_enabled").await, 0);
    assert_eq!(site.jobs(MAIL).await.len(), 4, "one notice for each setup");

    let (mai, codes) = enroll(&site, &mut browser, &mai).await;
    assert_eq!(browser.who(&site).await["mfa"], true, "a code was accepted");
    assert_eq!(site.events(&mai, "mfa_enabled").await, 1);
    let used = reauth(&site, &mut browser, &site.code(&mai)).await;
    assert_eq!(used.seen(), INVALID, "the first code is used");
    let again = browser.post(&site, "/me/2fa/setup", setup).await;
    assert_eq!(again.seen(), (409, "auth.mfa_already_on"));
    switch_off(&site, &mut browser, &mai, &codes).await;

    // Whoever has no confirmed address cannot begin.
    let lan = site.person("lan").await;
    let body = json!({ "password": PASSWORD });
    let mut browser = site.browser(&lan, false).await;
    let seen = browser.post(&site, "/me/2fa/setup", body).await;
    assert_eq!(seen.seen(), (403, "auth.verify_email"));
}

async fn switch_off(site: &Site, browser: &mut Browser, mai: &Account, codes: &[String]) {
    site.pass(90);
    let mut second = site.browser(mai, true).await;
    assert_eq!(second.who(site).await["mfa"], true);
    let before = site.picture(mai).await;
    let right = site.code(mai);
    let off = json!({ "password": WRONG, "code": right });
    let seen = browser.post(site, "/me/2fa/disable", off).await;
    assert_eq!(seen.seen(), BAD, "a code without the password");
    assert_eq!(site.picture(mai).await, before);
    let off = json!({ "password": PASSWORD, "code": wrong_code(site, mai) });
    let seen = browser.post(site, "/me/2fa/disable", off).await;
    assert_eq!(seen.seen(), INVALID, "the password without a code");
    assert_eq!(site.count(FAILURES, mai).await, 2, "with the used one");
    let notices = site.jobs(MAIL).await.len();
    let off = json!({ "password": PASSWORD, "code": right });
    let seen = browser.post(site, "/me/2fa/disable", off).await;
    assert_eq!(seen.seen(), OK, "{}", seen.body);
    for browser in [&mut *browser, &mut second] {
        let who = browser.who(site).await;
        assert_eq!((&who["guest"], &who["mfa"]), (&json!(false), &json!(false)));
    }
    let left = site
        .count(
            "select count(*) from identity.users where id = $1 and totp_secret_enc is null
                 and totp_enabled_at is null and mfa_key_id is null and mfa_failures = 0",
            mai,
        )
        .await;
    assert_eq!(left, 1, "nothing of the secret is left");
    assert_eq!(site.count(CODES, mai).await, 0, "nor of its codes");
    assert_eq!(site.events(mai, "mfa_disabled").await, 1);
    assert_eq!(site.jobs(MAIL).await.len(), notices + 1, "one notice");
    assert!(site.jobs(ALERT).await.is_empty(), "a reader is no alert");
    // The old recovery codes die with the old secret.
    site.pass(90);
    let (_, fresh) = enroll(site, browser, mai).await;
    assert!(fresh.iter().all(|code| !codes.contains(code)));
    let seen = reauth(site, browser, &codes[0]).await;
    assert_eq!(seen.seen(), INVALID);
}

/// The second step of a login: the ticket is bound, short-lived and good for one session.
#[tokio::test]
async fn ticket_opens_one_session() {
    let site = Site::new().await;
    let ha = site.person("ha").await;
    let mut browser = Browser::new();
    let ticket = browser.ticket(&site, &ha).await;
    let body = |ticket: &str, code: &str| json!({ "mfaTicket": ticket, "code": code });
    let path = "/auth/login/2fa";

    let right = site.code(&ha);
    let mut stranger = Browser::new();
    let seen = stranger.post(&site, path, body(&ticket, &right)).await;
    assert_eq!(seen.seen(), NO_TICKET, "another network");
    let seen = browser.post(&site, path, body("", &right)).await;
    assert_eq!(seen.seen(), NO_TICKET, "no ticket");
    assert_eq!(site.count(FAILURES, &ha).await, 0, "no code was compared");
    let seen = browser
        .post(&site, path, body(&ticket, &wrong_code(&site, &ha)))
        .await;
    assert_eq!(seen.seen(), INVALID);
    assert_eq!(site.count(FAILURES, &ha).await, 1);

    // At exactly 5 minutes it still opens.
    site.pass(300);
    let seen = browser
        .post(&site, path, body(&ticket, &site.code(&ha)))
        .await;
    assert_eq!(seen.seen(), OK, "{}", seen.body);
    assert_eq!(browser.who(&site).await["mfa"], true);
    for cookie in [SESSION, "vc_li", "__Host-vc_dev2"] {
        assert!(browser.cookies.contains_key(cookie), "{cookie}");
    }
    let sessions = "select count(*) from identity.sessions where user_id = $1";
    assert_eq!(site.count(sessions, &ha).await, 1);
    assert_eq!(site.events(&ha, "staff_login_new_device").await, 1);
    assert_eq!(site.jobs(ALERT).await.len(), 1);

    // A known device is no news. A ticket is used up by its login, whatever code comes.
    site.pass(90);
    let ticket = browser.ticket(&site, &ha).await;
    let seen = browser
        .post(&site, path, body(&ticket, &site.code(&ha)))
        .await;
    assert_eq!(seen.seen(), OK);
    assert_eq!(site.count(sessions, &ha).await, 1, "the old one is gone");
    assert_eq!(site.events(&ha, "staff_login_new_device").await, 1);
    let next = code_at(&ha.secret, site.step() + 1);
    let seen = browser.post(&site, path, body(&ticket, &next)).await;
    assert_eq!(seen.seen(), NO_TICKET, "used twice");
    let wrong = wrong_code(&site, &ha);
    let seen = browser.post(&site, path, body(&ticket, &wrong)).await;
    assert_eq!(seen.seen(), NO_TICKET, "used, and a wrong code");
    assert_eq!(site.count(FAILURES, &ha).await, 0, "no code was compared");
    site.pass(90);
    let ticket = browser.ticket(&site, &ha).await;
    site.pass(301);
    let seen = browser
        .post(&site, path, body(&ticket, &site.code(&ha)))
        .await;
    assert_eq!(seen.seen(), NO_TICKET, "five minutes and a second");
    one_ticket_in_parallel(&site).await;
}

/// Two different codes, both right, and one ticket: one session.
async fn one_ticket_in_parallel(site: &Site) {
    let sessions = "select count(*) from identity.sessions where user_id = $1";
    for round in 0..50 {
        let khoa = site.person("khoa").await;
        let mut browser = Browser::new();
        let ticket = browser.ticket(site, &khoa).await;
        let requests = [site.step(), site.step() + 1]
            .map(|step| {
                let code = code_at(&khoa.secret, step);
                let body = json!({ "mfaTicket": ticket, "code": code });
                browser.request("POST", "/auth/login/2fa", &body)
            })
            .into();
        let answers = together(site, requests).await;
        assert_eq!(how_many(&answers, OK), 1, "round {round}");
        assert_eq!(site.count(sessions, &khoa).await, 1, "round {round}");
    }
}

/// Never a staff route for whoever has the password and no code.
#[tokio::test]
async fn password_is_no_second_factor() {
    let site = Site::new().await;
    let (ha, vy, mai) = (
        site.person("ha").await,
        site.person("vy").await,
        site.person("mai").await,
    );
    let staff = format!("/admin/users/{}", mai.id);
    // First the good case: with a code the same route opens.
    let mut good = site.browser(&ha, true).await;
    assert_eq!(good.get(&site, &staff).await.seen(), (200, ""));

    for person in [&ha, &vy] {
        let mut browser = site.browser(person, false).await;
        let before = site.picture(&mai).await;
        let both = json!({ "password": PASSWORD, "code": PASSWORD });
        for path in [
            "/auth/reauth",
            "/me/2fa/enable",
            "/me/2fa/disable",
            "/auth/login/2fa",
        ] {
            let mut body = both.clone();
            body["mfaTicket"] = "x".into();
            let seen = browser.post(&site, path, body).await;
            assert!(seen.status >= 400, "{path}: {}", seen.status);
            assert_eq!(browser.get(&site, &staff).await.seen(), NEEDED, "{path}");
        }
        let body = json!({ "roles": ["admin"], "reason": "một lý do" });
        let path = format!("{staff}/roles");
        let seen = browser.send(&site, "PUT", &path, body).await;
        assert_eq!(seen.status, 403);
        assert_eq!(site.picture(&mai).await, before, "nothing changed");
    }
    // Staff cannot switch it off, not even with everything right.
    let mut browser = site.browser(&ha, true).await;
    let before = site.picture(&ha).await;
    let off = json!({ "password": PASSWORD, "code": site.code(&ha) });
    let seen = browser.post(&site, "/me/2fa/disable", off).await;
    assert_eq!(seen.seen(), (403, "auth.forbidden"));
    assert_eq!(site.picture(&ha).await, before);
    random_rows(&site, &ha, &staff).await;
}

/// 1,000 rows of 4 requests each, none with a right code.
async fn random_rows(site: &Site, ha: &Account, staff: &str) {
    let seed = Timestamp::now().as_offset().unix_timestamp_nanos() as u64;
    println!("seed {seed}");
    let mut state = seed;
    let mut random = |below: u64| {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % below
    };
    let start = site.browser(ha, false).await;
    for row in 0..1_000 {
        site.pass(1);
        site.run(OPEN, ha).await;
        let mut browser = start.elsewhere();
        let mut ticket = String::new();
        for _ in 0..4 {
            let code = match random(4) {
                0 => wrong_code(site, ha),
                1 => PASSWORD.to_owned(),
                2 => String::new(),
                _ => old_code(site, ha, 2 + random(50)),
            };
            let password = json!({ "password": PASSWORD, "code": code });
            match random(24) {
                0 => {
                    let seen = browser.login(site, ha).await;
                    ticket = seen.body["mfaTicket"].as_str().unwrap_or("").to_owned();
                }
                1 => drop(browser.post(site, "/me/2fa/setup", password).await),
                2..=5 => drop(browser.post(site, "/me/2fa/disable", password).await),
                6..=8 => drop(browser.post(site, "/me/2fa/enable", password).await),
                9..=13 => {
                    let body = json!({ "mfaTicket": ticket, "code": code });
                    drop(browser.post(site, "/auth/login/2fa", body).await);
                }
                _ => drop(reauth(site, &mut browser, &code).await),
            }
            let seen = browser.get(site, staff).await;
            assert_eq!(seen.seen(), NEEDED, "seed {seed}, row {row}");
        }
    }
    let with = "select count(*) from identity.sessions where user_id = $1 and mfa_at > $2";
    let new: i64 = sqlx::query_scalar(with)
        .bind(ha.id.as_uuid())
        .bind(at("2027-01-15T10:00:00Z").as_offset())
        .fetch_one(&site.look)
        .await
        .expect("count");
    assert_eq!(new, 0, "seed {seed}");
}

/// Ten wrong codes in a row close the step, from however many networks.
#[tokio::test]
async fn ten_wrong_codes_close_the_step() {
    let site = Site::new().await;
    for (name, alerts) in [("ha", 1), ("mai", 0)] {
        let mut person = site.person(name).await;
        let mut codes = Vec::new();
        let mut browser = site.browser(&person, false).await;
        if name == "mai" {
            (person, codes) = enroll(&site, &mut browser, &person).await;
            site.pass(90);
        }
        let wrong = wrong_code(&site, &person);
        let notices = site.jobs(MAIL).await.len();
        for n in 1..=10 {
            let seen = reauth(&site, &mut browser.elsewhere(), &wrong).await;
            assert_eq!(seen.seen(), INVALID, "{name}: code {n}");
        }
        let right = site.code(&person);
        for code in [&right].into_iter().chain(codes.first()) {
            let seen = reauth(&site, &mut browser.elsewhere(), code).await;
            assert_eq!(seen.seen(), LOCKED, "{name}: {code}");
        }
        let mut login = Browser::new();
        let ticket = login.ticket(&site, &person).await;
        let body = json!({ "mfaTicket": ticket, "code": right });
        let seen = login.post(&site, "/auth/login/2fa", body).await;
        assert_eq!(seen.seen(), LOCKED, "{name}: login");
        assert_eq!(site.jobs(MAIL).await.len(), notices + 1, "{name}");
        assert_eq!(site.events(&person, "mfa_locked").await, 1, "{name}");
        assert_eq!(site.jobs(ALERT).await.len(), alerts, "{name}");

        // Waiting does not open it. A new password does.
        site.pass(86_400);
        let right = site.code(&person);
        let seen = reauth(&site, &mut browser.elsewhere(), &right).await;
        assert_eq!(seen.seen(), LOCKED, "{name}: a day later");
        let mut conn = site.look.acquire().await.expect("a connection");
        set_password(&mut conn, person.id, PASSWORD)
            .await
            .expect("a new password");
        drop(conn);
        let mut browser = site.browser(&person, false).await;
        let seen = reauth(&site, &mut browser, &right).await;
        assert_eq!(seen.seen(), OK, "{name}: after the new password");
        sqlx::query("delete from platform.jobs")
            .execute(&site.look)
            .await
            .expect("empty the table");
    }
    hundred_at_once(&site).await;
    alerts_name_nobody(&site).await;
}

/// Whoever sends 100 codes at the same moment has ten tries as well.
async fn hundred_at_once(site: &Site) {
    for round in 0..10 {
        let khoa = site.person("khoa").await;
        let cookie = site.browser(&khoa, false).await;
        let body = json!({ "code": wrong_code(site, &khoa) });
        let requests = (0..100)
            .map(|_| cookie.elsewhere().request("POST", "/auth/reauth", &body))
            .collect();
        let answers = together(site, requests).await;
        let compared = how_many(&answers, INVALID);
        let closed = how_many(&answers, LOCKED);
        assert_eq!((compared, closed), (10, 90), "round {round}");
        assert_eq!(site.count(FAILURES, &khoa).await, 10);
        assert_eq!(site.events(&khoa, "mfa_locked").await, 1, "round {round}");
    }
}

/// `reset-2fa` and a closed step: one event and one alert each, and for a reader no alert.
async fn alerts_name_nobody(site: &Site) {
    let khoa = site.person("khoa").await;
    let mai = site.person("mai").await;
    let mut browser = site.browser(&mai, false).await;
    enroll(site, &mut browser, &mai).await;
    sqlx::query("delete from platform.jobs")
        .execute(&site.look)
        .await
        .expect("empty the table");
    for (person, alerts) in [(&mai, 0), (&khoa, 1)] {
        reset_2fa(&site.state, &person.email).await.expect("reset");
        assert_eq!(site.events(person, "mfa_reset").await, 1);
        assert_eq!(site.count(CODES, person).await, 0, "{}", person.handle);
        assert_eq!(site.jobs(ALERT).await.len(), alerts, "{}", person.handle);
    }
    let payloads: Vec<Value> = site.jobs(ALERT).await;
    let sent = site.work(ALERT, payloads.clone()).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    let number = payloads[0]["requestId"].as_str().expect("the request");
    for part in ["mfa_reset", number] {
        assert!(sent[0].contains(part), "{part}: {sent:?}");
    }
    for text in [sent[0].clone(), payloads[0].to_string()] {
        let id = khoa.id.to_string();
        for secret in [khoa.handle.as_str(), khoa.email.as_str(), id.as_str()] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}
