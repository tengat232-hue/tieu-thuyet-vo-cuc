//! `register`: a new account, its confirmed address, and the account that somebody prepared
//! with the address of another person.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use std::time::Duration;

use governance::api::Flag;
use identity::api::{RESERVED_HANDLES, TERMS_VERSION};
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::ears::Ears;
use crate::site::{
    BAD, Browser, CAPTCHA, CONFIRM, DAY, DONE, EXPIRED, HOUR, INVALID, LIMITED, MAIL, NEW,
    PASSWORD, REQUIRED, Site, WEAK, WRONG, form, stored_hash, unique,
};

const TAKEN: (u16, &str) = (409, "auth.email_taken");
const HANDLE_TAKEN: (u16, &str) = (409, "auth.handle_taken");
const NO_PASSWORD: (u16, &str) = (403, "auth.password_required");

/// How many accounts and jobs there are.
async fn size(site: &Site) -> (i64, i64) {
    sqlx::query_as(
        "select (select count(*) from identity.users), (select count(*) from platform.jobs)",
    )
    .fetch_one(&site.look)
    .await
    .expect("count")
}

#[tokio::test]
async fn happy_path() {
    let site = Site::new().await;
    order_of_the_checks(&site).await;
    what_an_account_may_hold(&site).await;

    let ears = Ears::open(&site).await;
    let email = format!("Lan.Moi.{}@Example.com", unique());
    let handle = format!("lan_moi_{}", unique());
    let mut browser = Browser::new();
    let body = form(&format!("  {email} "), &handle, PASSWORD);
    let answer = browser.post(&site, "/auth/register", body).await;
    assert_eq!(answer.seen(), (201, ""), "{}", answer.text);
    assert_eq!(answer.text, "", "no body");
    assert!(browser.cookies.is_empty(), "registering is no login");

    // The row, as typed but trimmed; what was agreed to, and when.
    let lan = site.registered(&email).await;
    assert_eq!(lan.handle, handle);
    let unverified = ("unverified".to_owned(), false, false);
    assert_eq!(site.state_of(&lan).await, unverified);
    let (name, bio, at, version): (String, String, OffsetDateTime, String) = sqlx::query_as(
        "select display_name, bio, terms_accepted_at, terms_version
         from identity.users where id = $1",
    )
    .bind(lan.id.as_uuid())
    .fetch_one(&site.look)
    .await
    .expect("the account");
    assert_eq!((name.as_str(), bio.as_str()), (handle.as_str(), ""));
    assert_eq!(at, site.now().as_offset(), "the time of the consent");
    assert_eq!(version, TERMS_VERSION);
    assert!(!TERMS_VERSION.trim().is_empty());
    let hash: String =
        sqlx::query_scalar("select password_hash from identity.credentials where user_id = $1")
            .bind(lan.id.as_uuid())
            .fetch_one(&site.look)
            .await
            .expect("the password");
    assert!(hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));

    // The job says whom and why. The token does not exist before the mail is written.
    let job = json!({ "userId": lan.id.as_uuid(), "purpose": "verify_email" });
    assert_eq!(site.jobs(MAIL).await, vec![job.clone()]);
    let tokens = "select count(*) from identity.email_tokens where user_id = $1";
    assert_eq!(site.count(tokens, &lan).await, 0, "a token without a mail");
    site.work_well(MAIL, job).await;
    let token = site.post.token(&email, CONFIRM);
    let mail = site.post.to(&email).pop().expect("the mail");
    assert!(!mail.subject.trim().is_empty(), "a mail with a subject");
    let stored: (Vec<u8>, String, OffsetDateTime, bool) = sqlx::query_as(
        "select token_hash, purpose, expires_at, used_at is null
         from identity.email_tokens where user_id = $1",
    )
    .bind(lan.id.as_uuid())
    .fetch_one(&site.look)
    .await
    .expect("one token");
    let end = site.now().as_offset() + Duration::from_secs(48 * HOUR);
    let expected = (stored_hash(&token), "verify_email".to_owned(), end, true);
    assert_eq!(stored, expected);
    let jobs: String =
        sqlx::query_scalar("select coalesce(string_agg(j::text, ' '), '') from platform.jobs j")
            .fetch_one(&site.look)
            .await
            .expect("the jobs");
    for secret in [token.as_str(), &email.to_lowercase()] {
        assert!(!jobs.to_lowercase().contains(&secret.to_lowercase()));
    }

    // She may log in before; confirming shows at once, although the session is cached.
    let seen = browser.login(&site, &email, PASSWORD).await;
    assert_eq!(seen.seen(), (200, ""), "{}", seen.text);
    assert_eq!(browser.me(&site).await.body["verified"], false);
    assert_eq!(browser.me(&site).await.body["roles"], json!(["reader"]));
    let seen = browser.verify(&site, &token, None).await;
    assert_eq!(seen.seen(), DONE, "{}", seen.text);
    let active = ("active".to_owned(), true, false);
    assert_eq!(site.state_of(&lan).await, active);
    assert_eq!(browser.me(&site).await.body["verified"], true);
    let again = browser.verify(&site, &token, None).await;
    assert_eq!(again.seen(), INVALID, "a token works once");

    let heard = ears.text().to_lowercase();
    for secret in [PASSWORD, &token, &email] {
        let secret = secret.to_lowercase();
        assert!(!heard.contains(&secret), "a log line holds {secret}");
    }
}

/// Flag, captcha, policy, insert. Everything is wrong, and only the first is told.
async fn order_of_the_checks(site: &Site) {
    let mai = site.person("mai").await;
    let before = size(site).await;
    let taken = mai.email.to_uppercase();
    let nobody = format!("nobody.{}@example.com", unique());

    // Whoever does not solve the captcha learns nothing about the address. The flag
    // `captcha` is off: it is about the login only.
    let mut answers = Vec::new();
    let broken = "lan".to_owned();
    for email in [&taken, &nobody, &broken] {
        for captcha in ["", "bad", "down"] {
            let mut body = form(email, &mai.handle, "short");
            body["captcha"] = json!(captcha);
            body["consent"] = json!(false);
            let answer = Browser::new().post(site, "/auth/register", body).await;
            assert_eq!(answer.seen(), CAPTCHA, "{captcha}: {}", answer.text);
            answers.push(answer.everything());
        }
    }
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");

    // The flag comes first, for the captcha costs a request to somebody else.
    site.flag(Flag::Registration, false).await;
    for captcha in ["good", "bad"] {
        let mut body = form(&taken, &mai.handle, "short");
        body["captcha"] = json!(captcha);
        let answer = Browser::new().post(site, "/auth/register", body).await;
        assert_eq!(answer.seen(), (403, "auth.registration_closed"));
    }
    site.flag(Flag::Registration, true).await;

    // The policy comes before the look into the table.
    let other = format!("other_{}", unique());
    let spaces = format!(" {} ", mai.email);
    for (email, handle, password, seen, field) in [
        (&taken, &mai.handle, "short", WEAK, "password"),
        (&taken, &mai.handle, PASSWORD, TAKEN, "email"),
        (&spaces, &other, PASSWORD, TAKEN, "email"),
        (&nobody, &mai.handle, PASSWORD, HANDLE_TAKEN, "handle"),
    ] {
        let body = form(email, handle, password);
        let answer = Browser::new().post(site, "/auth/register", body).await;
        assert_eq!(answer.seen(), seen, "{email} {handle}");
        assert_eq!(answer.fields(), [field], "{email} {handle}");
    }
    assert_eq!(size(site).await, before, "a refusal leaves nothing");
}

/// Each limit at its last right value and one past it.
async fn what_an_account_may_hold(site: &Site) {
    let before = size(site).await;
    let email = || format!("grenze.{}@example.com", unique());
    let handle = || format!("grenze_{}", unique());
    // One letter after NFC, three characters as typed.
    let letters = |n: usize| "e\u{302}\u{301}".repeat(n);
    let mut refused: Vec<(Value, (u16, &str), &str)> = Vec::new();
    let long = format!("{}@example.com", "a".repeat(65));
    let longer = format!("a@{}com", "b.".repeat(125));
    for bad in [
        "",
        "   ",
        "lan",
        "lan@",
        "@example.com",
        "lan@example",
        "lan@moi@example.com",
        "lan moi@example.com",
        "lan@example.com\r\nBcc: mai@example.com",
        "lan@example.com,mai@example.com",
        "Lan <lan@example.com>",
        "lần@example.com",
        "lan@exämple.com",
        &long,
        &longer,
    ] {
        let body = form(bad, &handle(), PASSWORD);
        refused.push((body, (422, "auth.email_invalid"), "email"));
    }
    let mut handles = vec!["", "ab", "Lan", "lan moi", "lan-moi", "lăn", "lan\n"];
    let too_long = "a".repeat(25);
    handles.push(&too_long);
    handles.extend(RESERVED_HANDLES);
    for bad in handles {
        let body = form(&email(), bad, PASSWORD);
        refused.push((body, (422, "auth.handle_invalid"), "handle"));
    }
    for (bad, why) in [
        (letters(7), "too_short"),
        ("a7 kW9!".to_owned(), "too_short"),
        (letters(129), "too_long"),
        ("password".to_owned(), "not_allowed"),
        ("PassWord".to_owned(), "not_allowed"),
    ] {
        let body = form(&email(), &handle(), &bad);
        let answer = Browser::new()
            .post(site, "/auth/register", body.clone())
            .await;
        assert_eq!(answer.body["error"]["fields"]["password"], why, "{bad}");
        refused.push((body, WEAK, "password"));
    }
    let mut body = form(&email(), &handle(), PASSWORD);
    body["consent"] = json!(false);
    refused.push((body, (422, "auth.consent_required"), "consent"));
    for (body, seen, field) in refused {
        let shown = body.to_string();
        let answer = Browser::new().post(site, "/auth/register", body).await;
        assert_eq!(answer.seen(), seen, "{shown}: {}", answer.text);
        assert_eq!(answer.fields(), [field], "{shown}");
    }
    assert_eq!(size(site).await, before, "a refusal leaves nothing");

    let short = format!("{:0>3}", unique() % 1_000);
    let full = format!("{:_>24}", unique());
    for (handle, password) in [(short, letters(8)), (full, letters(128))] {
        let email = email();
        let body = form(&email, &handle, &password);
        let answer = Browser::new().post(site, "/auth/register", body).await;
        assert_eq!(answer.seen(), (201, ""), "{handle}: {}", answer.text);
        let seen = Browser::new().login(site, &email, &password).await;
        assert_eq!(seen.seen(), (200, ""), "{handle}");
    }
    site.take_mails().await;
}

#[tokio::test]
async fn an_account_and_its_mail_come_together() {
    let site = Site::new().await;
    let before = size(&site).await;
    let refuse = |on: &str| {
        format!(
            "create function public.acc_refuse() returns trigger language plpgsql
                 as $$ begin raise exception 'the test says no'; end $$;
             create trigger acc_refuse before insert on {on}
                 for each row execute function public.acc_refuse()"
        )
    };
    let email = format!("lan.{}@example.com", unique());
    for table in [
        "platform.jobs",
        "identity.user_roles",
        "identity.credentials",
    ] {
        sqlx::raw_sql(&refuse(table))
            .execute(&site.look)
            .await
            .unwrap();
        let body = form(&email, "lan_moi", PASSWORD);
        let answer = Browser::new().post(&site, "/auth/register", body).await;
        assert!(answer.status >= 500, "{table}: {}", answer.status);
        assert_eq!(size(&site).await, before, "{table}: half an account");
        sqlx::raw_sql("drop function public.acc_refuse() cascade")
            .execute(&site.look)
            .await
            .unwrap();
    }
    let body = form(&email, "lan_moi", PASSWORD);
    let answer = Browser::new().post(&site, "/auth/register", body).await;
    assert_eq!(answer.seen(), (201, ""), "{}", answer.text);
}

#[tokio::test]
async fn token_once_in_parallel() {
    let site = Site::new().await;
    let lan = site.person("lan").await;
    let browser = site.browser(&lan, false).await;
    for round in 0..50 {
        site.run(
            "update identity.users set status = 'unverified', email_verified_at = null
             where id = $1",
            &lan,
        )
        .await;
        let token = site.plant_token(&lan, "verify_email", 48 * HOUR).await;
        let number = if round == 0 { 20 } else { 5 };
        let body = json!({ "token": token });
        let requests = (0..number)
            .map(|_| browser.request("POST", "/auth/verify-email", &body))
            .collect();
        let answers = site.together(requests).await;
        let won = answers.iter().filter(|a| a.seen() == DONE).count();
        let lost = answers.iter().filter(|a| a.seen() == INVALID).count();
        assert_eq!((won, lost), (1, number - 1), "round {round}");
        assert_eq!(site.state_of(&lan).await.0, "active", "round {round}");
    }
    exact_to_the_second(&site).await;
    only_the_newest(&site).await;
    one_account(&site).await;
}

async fn exact_to_the_second(site: &Site) {
    for (seconds, seen) in [(48 * HOUR, DONE), (48 * HOUR + 1, EXPIRED)] {
        let lan = site.person("lan").await;
        let mut browser = site.browser(&lan, false).await;
        let answer = browser
            .post(site, "/auth/verify-email/resend", Value::Null)
            .await;
        assert_eq!(answer.seen(), DONE, "{}", answer.text);
        site.deliver().await;
        let token = site.post.token(&lan.email, CONFIRM);
        site.pass(seconds);
        // A fresh session, so that its last look is not what changes.
        let mut browser = site.browser(&lan, false).await;
        let before = site.picture(&lan).await;
        let answer = browser.verify(site, &token, None).await;
        assert_eq!(answer.seen(), seen, "{seconds} s");
        if seen == EXPIRED {
            assert_eq!(site.picture(&lan).await, before, "{seconds} s");
            assert_eq!(browser.verify(site, "x", None).await.seen(), INVALID);
        }
    }
}

/// "Send again" is answered with 204 each time. After the third mail of an hour none is sent,
/// and the token of the third goes on working.
async fn only_the_newest(site: &Site) {
    let email = format!("moi.{}@example.com", unique());
    let body = form(&email, &format!("moi_{}", unique()), PASSWORD);
    let answer = Browser::new().post(site, "/auth/register", body).await;
    assert_eq!(answer.seen(), (201, ""), "{}", answer.text);
    site.deliver().await;
    let mut tokens = vec![site.post.token(&email, CONFIRM)];
    let lan = site.registered(&email).await;
    site.pass(HOUR);
    let mut browser = site.browser(&lan, false).await;
    for mails in [2, 3, 4, 4] {
        let answer = browser
            .post(site, "/auth/verify-email/resend", Value::Null)
            .await;
        assert_eq!(answer.seen(), DONE, "{mails}: {}", answer.text);
        site.deliver().await;
        assert_eq!(site.post.to(&email).len(), mails, "the mails to {email}");
        tokens.push(site.post.token(&email, CONFIRM));
        site.pass(10);
    }
    tokens.dedup();
    assert_eq!(tokens.len(), 4, "each mail has its own token");
    let newest = tokens.pop().expect("a token");
    for old in &tokens {
        let answer = browser.verify(site, old, None).await;
        assert_eq!(answer.seen(), INVALID, "an older token");
    }
    assert_eq!(site.state_of(&lan).await.0, "unverified");
    assert_eq!(browser.verify(site, &newest, None).await.seen(), DONE);

    // Nothing is left to confirm, and a guest has nothing to confirm.
    site.pass(HOUR);
    let answer = browser
        .post(site, "/auth/verify-email/resend", Value::Null)
        .await;
    assert_eq!(answer.seen(), DONE);
    site.deliver().await;
    assert_eq!(site.post.to(&email).len(), 4, "confirmed already");
    let answer = Browser::new()
        .post(site, "/auth/verify-email/resend", Value::Null)
        .await;
    assert_eq!(answer.seen(), REQUIRED);
}

/// Two registrations at the same moment with one address, or with one handle.
async fn one_account(site: &Site) {
    for round in 0..8 {
        let number = unique();
        let (emails, handles, lost) = if round < 4 {
            (["Hai", "hAi"], ["hai", "ba"], TAKEN)
        } else {
            (["hai", "ba"], ["hai", "hai"], HANDLE_TAKEN)
        };
        let mut requests = Vec::new();
        for (email, handle) in emails.iter().zip(handles) {
            let email = format!("{email}.{number}@example.com");
            let body = form(&email, &format!("{handle}_{number}"), PASSWORD);
            requests.push(Browser::new().request("POST", "/auth/register", &body));
        }
        let before = size(site).await;
        let answers = site.together(requests).await;
        let mut seen: Vec<(u16, &str)> = answers.iter().map(|a| a.seen()).collect();
        seen.sort_unstable();
        assert_eq!(seen, [(201, ""), lost], "round {round}");
        let after = size(site).await;
        assert_eq!(after, (before.0 + 1, before.1 + 1), "round {round}");
    }
    site.take_mails().await;
}

/// The account that an attacker made with the address of `mai`, from the start to the end.
#[tokio::test]
async fn prepared_account_is_useless() {
    let site = Site::new().await;
    let email = format!("mai.{}@example.com", unique());
    let theirs = "Mật khẩu của kẻ gian 13";
    let mut attacker = Browser::new();
    let body = form(&email, &format!("mai_{}", unique()), theirs);
    let answer = attacker.post(&site, "/auth/register", body).await;
    assert_eq!(answer.seen(), (201, ""), "{}", answer.text);
    let seen = attacker.login(&site, &email, theirs).await;
    assert_eq!(seen.seen(), (200, ""), "an unconfirmed account may log in");
    let setup = json!({ "password": theirs });
    let answer = attacker.post(&site, "/me/2fa/setup", setup).await;
    assert_eq!(answer.seen(), (403, "auth.verify_email"));
    site.deliver().await;
    let token = site.post.token(&email, CONFIRM);
    let account = site.registered(&email).await;

    // Mai opens the link, first without a password and then with one that is wrong. A
    // session of somebody else is worth as little as none.
    let other = site.person("binh").await;
    let mut mai = Browser::new();
    let mut binh = site.browser(&other, false).await;
    let before = site.picture(&account).await;
    for browser in [&mut mai, &mut binh] {
        let answer = browser.verify(&site, &token, None).await;
        assert_eq!(answer.seen(), NO_PASSWORD, "{}", answer.text);
        let answer = browser.verify(&site, &token, Some(NEW)).await;
        assert_eq!(answer.seen(), BAD);
        assert_eq!(site.picture(&account).await, before, "nothing changed");
    }

    // She sets a new password through the mail, and the account is hers alone.
    let reset = site.reset_token(&account).await;
    let planted = site.plant_token(&account, "reset_password", HOUR).await;
    assert!(!attacker.is_guest(&site).await);
    let answer = mai.confirm_reset(&site, &reset, NEW).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    assert!(attacker.is_guest(&site).await, "the attacker's session");
    let active = ("active".to_owned(), true, false);
    assert_eq!(site.state_of(&account).await, active, "confirmed");
    for (token, password) in [(&token, theirs), (&token, NEW)] {
        let answer = attacker.verify(&site, token, Some(password)).await;
        assert_eq!(answer.seen(), INVALID, "the older link");
    }
    let answer = attacker.confirm_reset(&site, &planted, theirs).await;
    assert_eq!(answer.seen(), INVALID, "another open token");
    let answer = attacker.login(&site, &email, theirs).await;
    assert_eq!(answer.seen(), BAD, "the password of the attacker");
    assert!(attacker.is_guest(&site).await);
    assert_eq!(mai.login(&site, &email, NEW).await.seen(), (200, ""));

    the_right_ways(&site).await;
}

async fn the_right_ways(site: &Site) {
    // Whoever can read the mail and is logged in needs no password.
    let lan = site.person("lan").await;
    let token = site.plant_token(&lan, "verify_email", HOUR).await;
    let mut browser = site.browser(&lan, false).await;
    assert_eq!(browser.verify(site, &token, None).await.seen(), DONE);

    // The password alone does it as well. It is no login.
    let lan = site.person("lan").await;
    let token = site.plant_token(&lan, "verify_email", HOUR).await;
    let mut browser = Browser::new();
    let answer = browser.verify(site, &token, Some(PASSWORD)).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    assert!(browser.cookies.is_empty(), "confirming is no login");
    assert_eq!(site.state_of(&lan).await.0, "active");

    // A token for a new password confirms nothing here.
    let lan = site.person("lan").await;
    let mut browser = site.browser(&lan, false).await;
    let wrong_kind = site.plant_token(&lan, "reset_password", HOUR).await;
    let answer = browser.verify(site, &wrong_kind, None).await;
    assert_eq!(answer.seen(), INVALID, "a token of the other kind");
    assert_eq!(site.state_of(&lan).await.0, "unverified");

    // The password counts like one at the login: five wrong ones, then a wait for both.
    let token = site.plant_token(&lan, "verify_email", DAY).await;
    let mut guesser = Browser::new();
    for n in 1..=5 {
        let answer = guesser.verify(site, &token, Some(WRONG)).await;
        assert_eq!(answer.seen(), BAD, "guess {n}");
    }
    let answer = guesser.verify(site, &token, Some(PASSWORD)).await;
    assert_eq!(answer.seen(), LIMITED, "also with the right one");
    assert!(answer.headers.contains_key("retry-after"));
    let answer = guesser.login(site, &lan.email, PASSWORD).await;
    assert_eq!(answer.seen(), LIMITED, "one counter for both");
    assert_eq!(site.state_of(&lan).await.0, "unverified");

    // Somebody who has left does not come back through a link.
    let mut browser = site.browser(&lan, false).await;
    let body = json!({ "password": PASSWORD });
    let answer = browser.send(site, "DELETE", "/me", body).await;
    assert_eq!(answer.seen(), (202, ""), "{}", answer.text);
    let answer = Browser::new().verify(site, &token, Some(PASSWORD)).await;
    assert_eq!(answer.seen(), INVALID, "the link of a deleted account");
    let left = ("deleted".to_owned(), false, true);
    assert_eq!(site.state_of(&lan).await, left);
}
