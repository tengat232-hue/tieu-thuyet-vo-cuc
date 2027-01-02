//! `reset`: a new password through the mail, and a changed one.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use governance::api::Flag;
use serde_json::json;
use time::OffsetDateTime;

use crate::ears::Ears;
use crate::site::{
    ALERT, Account, BAD, Browser, CAPTCHA, DAY, DEVICE, DONE, EXPIRED, HOUR, INVALID, LIMITED,
    MAIL, NEW, PASSWORD, RESET, SESSION, Site, WEAK, WRONG, token_in, unique,
};

const SESSIONS: &str = "select count(*) from identity.sessions where user_id = $1";
const CODES: &str = "select count(*) from identity.recovery_codes where user_id = $1";

async fn secret_of(site: &Site, account: &Account) -> Option<Vec<u8>> {
    sqlx::query_scalar(
        "select totp_secret_enc from identity.users
         where id = $1 and totp_enabled_at is not null",
    )
    .bind(account.id.as_uuid())
    .fetch_optional(&site.look)
    .await
    .expect("the secret")
}

/// Nobody learns from this route whether an address belongs to somebody: the same answer,
/// the same statements, and a job for every request. Whom to write to is decided later.
#[tokio::test]
async fn no_enumeration() {
    let site = Site::new().await;
    let ears = Ears::open(&site).await;
    let mai = site.person("mai").await;
    let lan = site.person("lan").await;
    let son = site.person("son").await;
    let banned = site.person("tu").await;
    let gone = site.person("binh").await;
    let left = "update identity.users set status = 'deleted', deleted_at = now() where id = $1";
    site.run(left, &gone).await;
    let addresses = [
        mai.email.clone(),
        format!("nobody.{}@example.com", unique()),
        banned.email.clone(),
        gone.email.clone(),
        format!("  {} ", lan.email.to_uppercase()),
        son.email.clone(),
        "this is no address".to_owned(),
    ];

    // Without the right captcha nothing is written, for nobody.
    for email in &addresses {
        for captcha in ["", "bad", "down"] {
            let body = json!({ "email": email, "captcha": captcha });
            let path = "/auth/password-reset";
            let answer = Browser::new().post(&site, path, body).await;
            assert_eq!(answer.seen(), CAPTCHA, "{email}: {}", answer.text);
        }
    }
    assert!(site.jobs(MAIL).await.is_empty());

    let mut usual = None;
    for round in 0..6 {
        for email in &addresses {
            ears.queries();
            let answer = Browser::new().ask_reset(&site, email).await;
            assert_eq!(answer.seen(), (202, ""), "{email}: {}", answer.text);
            let seen = (answer.everything(), ears.queries());
            // The first round fills the caches.
            if round > 0 {
                let usual = usual.get_or_insert_with(|| seen.clone());
                assert_eq!(*usual, seen, "{email} differs");
            }
        }
    }
    one_job_each(&site, 6 * addresses.len()).await;
    site.deliver().await;
    for (account, mails) in [(&mai, 3), (&lan, 3), (&son, 3), (&banned, 0), (&gone, 0)] {
        let sent = site.post.to(&account.email);
        assert_eq!(sent.len(), mails, "{}", account.handle);
        assert!(sent.iter().all(|mail| token_in(mail, RESET).is_some()));
    }
    assert_eq!(site.post.count(), 9, "nobody else gets a mail");

    // Many requests for one address change nothing: 202, and no fourth mail.
    for _ in 0..30 {
        let answer = Browser::new().ask_reset(&site, &mai.email).await;
        assert_eq!(answer.seen(), (202, ""));
    }
    site.deliver().await;
    assert_eq!(site.post.count(), 9, "3 an hour");
    notice_without_budget(&site).await;

    let heard = ears.text().to_lowercase();
    for account in [&mai, &lan, &son, &banned, &gone] {
        assert!(!heard.contains(&account.email), "a log line names somebody");
    }
}

/// One row for each request, all of one shape, and none that could be told from the others.
async fn one_job_each(site: &Site, number: usize) {
    let shapes: Vec<(String, i64)> = sqlx::query_as(
        "select concat_ws(' ', kind, dedupe_key is null, payload ->> 'purpose',
                    length(payload::text), max_attempts, lane), count(*)
         from platform.jobs group by 1",
    )
    .fetch_all(&site.look)
    .await
    .expect("the jobs");
    assert_eq!(shapes.len(), 1, "{shapes:?}");
    assert_eq!(usize::try_from(shapes[0].1).unwrap(), number);
    for job in site.jobs(MAIL).await {
        let mut keys: Vec<&String> = job.as_object().expect("an object").keys().collect();
        keys.sort_unstable();
        assert_eq!(keys, ["purpose", "userId"], "{job}");
        assert_eq!(job["purpose"], "reset_password");
        let user = job["userId"].as_str().expect("a text");
        assert!(user.parse::<uuid::Uuid>().is_ok(), "{user} is no user id");
    }
}

/// Nine mails are out. With 10 a day, the part of the resets is used up, the last one is
/// for a notice.
async fn notice_without_budget(site: &Site) {
    site.mails_per_day(10).await;
    let binh = site.person("binh").await;
    let answer = Browser::new().ask_reset(site, &binh.email).await;
    assert_eq!(answer.seen(), (202, ""), "also without a budget");
    site.deliver().await;
    assert_eq!(site.post.count(), 9, "the budget of the resets is used up");
    let mut browser = site.browser(&binh, false).await;
    let body = json!({ "current": PASSWORD, "next": NEW });
    let answer = browser.post(site, "/me/password", body).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    site.deliver().await;
    let mails = site.post.to(&binh.email);
    assert_eq!(mails.len(), 1, "the notice of a new password");
    assert_eq!(token_in(&mails[0], RESET), None);
}

#[tokio::test]
async fn revokes_everything() {
    let site = Site::new().await;
    let ha = site.person("ha").await;
    let mut sessions = Vec::new();
    for _ in 0..3 {
        let mut browser = site.browser(&ha, true).await;
        assert!(!browser.is_guest(&site).await);
        sessions.push(browser);
    }
    let older = site.reset_token(&ha).await;
    let token = site.reset_token(&ha).await;
    let planted = site.plant_token(&ha, "reset_password", HOUR).await;
    let verify = site.plant_token(&ha, "verify_email", HOUR).await;
    site.run(
        "update identity.users set mfa_failures = 10, mfa_locked_at = now() where id = $1",
        &ha,
    )
    .await;
    let secret = secret_of(&site, &ha).await;
    assert!(secret.is_some());

    // What does not work leaves the token as it is.
    let before = site.picture(&ha).await;
    let mut browser = Browser::new();
    for (token, password, seen) in [
        (&older, NEW, INVALID),
        (&verify, NEW, INVALID),
        (&token.to_lowercase(), NEW, INVALID),
        (&format!("{token}="), NEW, INVALID),
        (&token, "short", WEAK),
        (&token, "password", WEAK),
    ] {
        let answer = browser.confirm_reset(&site, token, password).await;
        assert_eq!(answer.seen(), seen, "{token} {password}");
        if seen == WEAK {
            assert_eq!(answer.fields(), ["password"]);
        }
        assert_eq!(site.picture(&ha).await, before, "{token} {password}");
    }

    let answer = browser.confirm_reset(&site, &token, NEW).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    assert!(!answer.sets(SESSION), "a new password is no login");
    assert!(answer.sets(DEVICE), "the way in during an attack (ID-01)");
    for browser in &mut sessions {
        assert!(browser.is_guest(&site).await, "an old session");
    }
    assert_eq!(site.count(SESSIONS, &ha).await, 0);
    for old in [&token, &planted, &older] {
        let answer = Browser::new().confirm_reset(&site, old, WRONG).await;
        assert_eq!(answer.seen(), INVALID, "a token after the reset");
    }
    let answer = Browser::new().verify(&site, &verify, Some(NEW)).await;
    assert_eq!(answer.seen(), INVALID, "a token of the other kind");

    // The second factor stays, its closed step is open again.
    assert_eq!(secret_of(&site, &ha).await, secret, "2FA is still on");
    assert_eq!(site.count(CODES, &ha).await, 2);
    let open = "select count(*) from identity.users
                where id = $1 and mfa_failures = 0 and mfa_locked_at is null";
    assert_eq!(site.count(open, &ha).await, 1);
    let answer = browser.login(&site, &ha.email, PASSWORD).await;
    assert_eq!(answer.seen(), BAD, "the old password");
    let answer = browser.login(&site, &ha.email, NEW).await;
    assert_eq!(answer.seen(), (200, ""), "{}", answer.text);
    assert_eq!(answer.body["mfaRequired"], true);

    // One event, one alert because she is staff, one notice without a link.
    assert_eq!(site.events(&ha, "password_changed").await, 1);
    let alerts = site.jobs(ALERT).await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(alerts[0]["kind"], "password_changed");
    one_notice(&site, &ha).await;

    half_an_hour(&site).await;
    states_survive(&site).await;
    known_devices_end(&site).await;
}

async fn one_notice(site: &Site, account: &Account) {
    let before = site.post.to(&account.email).len();
    site.deliver().await;
    let mails = site.post.to(&account.email);
    assert_eq!(mails.len(), before + 1, "one notice");
    let notice = mails.last().expect("the notice");
    assert_eq!(token_in(notice, RESET), None, "{}", notice.text);
}

async fn half_an_hour(site: &Site) {
    for (seconds, seen) in [(1_800, DONE), (1_801, EXPIRED)] {
        let mai = site.person("mai").await;
        let token = site.reset_token(&mai).await;
        site.pass(seconds);
        let before = site.picture(&mai).await;
        let answer = Browser::new().confirm_reset(site, &token, NEW).await;
        assert_eq!(answer.seen(), seen, "{seconds} s");
        if seen == EXPIRED {
            assert_eq!(site.picture(&mai).await, before, "{seconds} s");
        }
    }
}

/// A new password lifts no sanction and brings nobody back. It confirms an address.
async fn states_survive(site: &Site) {
    let lan = site.person("lan").await;
    let token = site.reset_token(&lan).await;
    let answer = Browser::new().confirm_reset(site, &token, NEW).await;
    assert_eq!(answer.seen(), DONE);
    let active = ("active".to_owned(), true, false);
    assert_eq!(site.state_of(&lan).await, active);

    let son = site.person("son").await;
    let token = site.reset_token(&son).await;
    let end = "select count(*) from identity.users
               where id = $1 and status = 'suspended' and suspended_until is not null";
    let answer = Browser::new().confirm_reset(site, &token, NEW).await;
    assert_eq!(answer.seen(), DONE);
    assert_eq!(site.count(end, &son).await, 1, "still suspended");
    let answer = Browser::new().login(site, &son.email, NEW).await;
    assert_eq!(answer.seen(), (403, "auth.suspended"));

    // The mail was on its way when the account was banned, or left.
    for change in [
        "update identity.users set status = 'banned' where id = $1",
        "update identity.users set status = 'deleted', deleted_at = now() where id = $1",
        "update identity.users set status = 'banned', deleted_at = now() where id = $1",
    ] {
        let mai = site.person("mai").await;
        let token = site.reset_token(&mai).await;
        site.run(change, &mai).await;
        let before = site.picture(&mai).await;
        let answer = Browser::new().confirm_reset(site, &token, NEW).await;
        assert_eq!(answer.seen(), INVALID, "{change}");
        assert_eq!(site.picture(&mai).await, before, "{change}");
    }
}

/// During an attack only known devices get in without a captcha. After a new password that
/// is the browser that set it, and no older one.
async fn known_devices_end(site: &Site) {
    let mai = site.person("mai").await;
    let mut old = Browser::new();
    let answer = old.login(site, &mai.email, PASSWORD).await;
    assert_eq!(answer.seen(), (200, ""));
    assert!(old.cookies.contains_key(DEVICE));
    let token = site.reset_token(&mai).await;
    let mut new = Browser::new();
    assert_eq!(new.confirm_reset(site, &token, NEW).await.seen(), DONE);
    site.flag(Flag::Captcha, true).await;
    for _ in 0..3 {
        let answer = Browser::new().login(site, &mai.email, WRONG).await;
        assert_eq!(answer.seen(), BAD);
    }
    let answer = old.login(site, &mai.email, NEW).await;
    assert_eq!(answer.seen(), (403, "auth.captcha_required"));
    let answer = new.login(site, &mai.email, NEW).await;
    assert_eq!(answer.seen(), (200, ""), "{}", answer.text);
    site.flag(Flag::Captcha, false).await;
}

/// Five people click at once: one password is set, and it is that of the one who was told so.
#[tokio::test]
async fn token_once_in_parallel() {
    let site = Site::new().await;
    for round in 0..6 {
        let mai = site.person("mai").await;
        let token = site.plant_token(&mai, "reset_password", 1_800).await;
        let password = |n: usize| format!("Mật khẩu số {n} của Mai");
        let requests = (0..5)
            .map(|n| {
                let body = json!({ "token": token, "password": password(n) });
                Browser::new().request("POST", "/auth/password-reset/confirm", &body)
            })
            .collect();
        let answers = site.together(requests).await;
        let won = answers.iter().filter(|a| a.seen() == DONE).count();
        let lost = answers.iter().filter(|a| a.seen() == INVALID).count();
        assert_eq!((won, lost), (1, 4), "round {round}");
        assert_eq!(site.events(&mai, "password_changed").await, 1);
        let mut right = 0;
        for n in 0..5 {
            let mut browser = Browser::new();
            let answer = browser.login(&site, &mai.email, &password(n)).await;
            right += usize::from(answer.seen() == (200, ""));
        }
        assert_eq!(right, 1, "round {round}: one password");
    }
}

/// The last moment of a session, and when its second factor was seen.
async fn life_of_a_session(
    site: &Site,
    account: &Account,
) -> (OffsetDateTime, Option<OffsetDateTime>) {
    sqlx::query_as(
        "select absolute_expires_at, mfa_at from identity.sessions where user_id = $1 limit 1",
    )
    .bind(account.id.as_uuid())
    .fetch_one(&site.look)
    .await
    .expect("a session")
}

/// `POST /me/password`: this session goes on with a new token, all others end.
#[tokio::test]
async fn change_keeps_this_session() {
    let site = Site::new().await;
    let ha = site.person("ha").await;
    let mut here = site.browser(&ha, true).await;
    let mut there = site.browser(&ha, true).await;
    let token = site.reset_token(&ha).await;
    let kept = life_of_a_session(&site, &ha).await;
    site.pass(60);
    assert!(!there.is_guest(&site).await);

    let before = site.picture(&ha).await;
    for (current, next, seen) in [
        (WRONG, NEW, BAD),
        (WRONG, "short", BAD),
        (PASSWORD, "short", WEAK),
        (PASSWORD, "PassWord", WEAK),
    ] {
        let body = json!({ "current": current, "next": next });
        let answer = here.post(&site, "/me/password", body).await;
        assert_eq!(answer.seen(), seen, "{current} {next}");
        if seen == WEAK {
            assert_eq!(answer.fields(), ["next"]);
        }
        assert_eq!(site.picture(&ha).await, before, "{current} {next}");
    }

    let mut stolen = here.clone();
    let body = json!({ "current": PASSWORD, "next": NEW });
    let answer = here.post(&site, "/me/password", body).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    assert_ne!(here.cookies[SESSION], stolen.cookies[SESSION]);
    assert!(answer.sets(DEVICE), "the old device cookie is dead");
    assert!(stolen.is_guest(&site).await, "the old token");
    assert!(there.is_guest(&site).await, "the other session");
    assert!(!here.is_guest(&site).await, "this session goes on");
    assert_eq!(site.count(SESSIONS, &ha).await, 1);
    let now = life_of_a_session(&site, &ha).await;
    assert_eq!(now, kept, "no longer life, the same second factor");
    let answer = Browser::new().confirm_reset(&site, &token, WRONG).await;
    assert_eq!(answer.seen(), INVALID, "an open token");
    assert!(secret_of(&site, &ha).await.is_some(), "2FA is still on");
    let answer = Browser::new().login(&site, &ha.email, PASSWORD).await;
    assert_eq!(answer.seen(), BAD, "the old password");
    let answer = Browser::new().login(&site, &ha.email, NEW).await;
    assert_eq!(answer.seen(), (200, ""));
    assert_eq!(site.events(&ha, "password_changed").await, 1);
    assert_eq!(site.jobs(ALERT).await.len(), 1);
    one_notice(&site, &ha).await;

    // A stolen session is no place to guess the password.
    let mai = site.person("mai").await;
    let mut browser = site.browser(&mai, false).await;
    for n in 1..=6 {
        let current = if n == 6 { PASSWORD } else { WRONG };
        let body = json!({ "current": current, "next": NEW });
        let answer = browser.post(&site, "/me/password", body).await;
        assert_eq!(answer.seen(), if n == 6 { LIMITED } else { BAD }, "{n}");
        assert_eq!(answer.headers.contains_key("retry-after"), n == 6);
    }
    site.pass(DAY);
    let body = json!({ "current": PASSWORD, "next": NEW });
    let answer = browser.post(&site, "/me/password", body).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
}
