//! `mail`: the job that writes to people. Whom it writes to, how often, what a mail may
//! hold, and what happens when the mail server is away.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use platform::jobs::JobError;
use platform::ports::PortError;
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::ears::Ears;
use crate::site::{
    Account, Browser, CONFIRM, DONE, HOUR, LIMIT, MAIL, NEW, PASSWORD, RESET, Site, token_in,
};

fn job(account: &Account, purpose: &str) -> Value {
    json!({ "userId": account.id.as_uuid(), "purpose": purpose })
}

async fn write(site: &Site, account: &Account, purpose: &str) -> usize {
    site.work_well(MAIL, job(account, purpose)).await;
    site.post.to(&account.email).len()
}

/// At most 3 an hour and 10 a day for one person and one purpose, also in parallel.
#[tokio::test]
async fn budget_of_one_person() {
    let site = Site::new().await;
    let lan = site.person("lan").await;

    // Twelve workers have the same idea at the same moment.
    let mut running = JoinSet::new();
    let handlers = site.state.registry.job_handlers();
    let handler = handlers.iter().find(|job| job.kind == MAIL);
    let handler = handler.expect("the handler of the mails").handler;
    for _ in 0..12 {
        running.spawn(handler(site.context(), job(&lan, "verify_email")));
    }
    let done = tokio::time::timeout(LIMIT, running.join_all())
        .await
        .expect("the jobs end");
    assert!(done.iter().all(Result::is_ok), "too many is no error");
    assert_eq!(site.post.to(&lan.email).len(), 3, "in the first hour");

    // Another purpose and another person have a budget of their own.
    assert_eq!(write(&site, &lan, "reset_password").await, 4);
    let other = site.person("lan").await;
    assert_eq!(write(&site, &other, "verify_email").await, 1);

    // A mail counts for 60 minutes, not one second less.
    site.pass(HOUR - 1);
    assert_eq!(write(&site, &lan, "verify_email").await, 4);
    site.pass(1);
    for mails in [5, 6, 7, 7] {
        assert_eq!(write(&site, &lan, "verify_email").await, mails);
    }
    site.pass(HOUR);
    for mails in [8, 9, 10, 10] {
        assert_eq!(write(&site, &lan, "verify_email").await, mails);
    }
    // Nine of ten are used. The day ends 24 hours after the first three.
    site.pass(HOUR);
    for mails in [11, 11] {
        assert_eq!(write(&site, &lan, "verify_email").await, mails);
    }
    // The hourly job tidies the book. It may forget only what no longer counts.
    site.pass(21 * HOUR - 1);
    site.finish().await;
    assert_eq!(write(&site, &lan, "verify_email").await, 11);
    site.pass(1);
    for mails in [12, 13, 14, 14] {
        assert_eq!(write(&site, &lan, "verify_email").await, mails);
    }

    // A mail that is not written does not end the token of the last one that was.
    let token = site.post.token(&lan.email, CONFIRM);
    let mut browser = site.browser(&lan, false).await;
    assert_eq!(browser.verify(&site, &token, None).await.seen(), DONE);

    let book = "select count(*) from identity.sent_mails where user_id = $1";
    assert!(site.count(book, &lan).await > 0);
    site.pass(24 * HOUR + 1);
    site.finish().await;
    assert_eq!(site.count(book, &lan).await, 0, "a day later");
}

/// All mails of a day together. Registration and reset leave a fifth to the notices.
#[tokio::test]
async fn budget_of_the_day() {
    let site = Site::new().await;
    site.mails_per_day(11).await;
    // 80% of 11 are 8.8, so 8 mails.
    for n in 0..10 {
        let (name, purpose) = if n % 2 == 0 {
            ("lan", "verify_email")
        } else {
            ("mai", "reset_password")
        };
        let person = site.person(name).await;
        let mails = write(&site, &person, purpose).await;
        assert_eq!(mails, usize::from(n < 8), "mail {n}");
    }
    for n in 0..5 {
        let person = site.person("binh").await;
        let mails = write(&site, &person, "password_changed").await;
        assert_eq!(mails, usize::from(n < 3), "notice {n}");
    }

    // 24 hours later everything is free, and notices may use what the others leave.
    site.pass(24 * HOUR - 1);
    let last = site.person("binh").await;
    assert_eq!(write(&site, &last, "password_changed").await, 0);
    site.pass(1);
    for n in 0..12 {
        let person = site.person("binh").await;
        let mails = write(&site, &person, "password_changed").await;
        assert_eq!(mails, usize::from(n < 11), "notice {n} of the second day");
    }
    let person = site.person("mai").await;
    assert_eq!(write(&site, &person, "reset_password").await, 0);
}

/// The mail server is away for an hour: the job comes back, and the mail still arrives.
#[tokio::test]
async fn a_failed_mail_costs_nothing() {
    let site = Site::new().await;
    let ears = Ears::open(&site).await;
    let mai = site.person("mai").await;
    let away = PortError::Unavailable("the test says so".to_owned());
    *site.post.trouble.lock().unwrap() = Some(away);
    for n in 0..11 {
        let result = site.work(MAIL, job(&mai, "reset_password")).await;
        assert!(matches!(result, Err(JobError::Retry(_))), "try {n}");
    }
    for final_one in [PortError::Rejected(550), PortError::Invalid("address")] {
        *site.post.trouble.lock().unwrap() = Some(final_one);
        let result = site.work(MAIL, job(&mai, "reset_password")).await;
        assert!(matches!(result, Err(JobError::Permanent(_))));
    }
    *site.post.trouble.lock().unwrap() = None;
    for mails in [1, 2, 3, 3] {
        assert_eq!(write(&site, &mai, "reset_password").await, mails);
    }
    let token = site.post.token(&mai.email, RESET);
    let answer = Browser::new().confirm_reset(&site, &token, NEW).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    let heard = ears.text();
    for secret in [mai.email.as_str(), &token] {
        assert!(!heard.contains(secret), "a log line holds {secret}");
    }
}

/// Every purpose gives a mail, those of ID-03 as they come out of its routes. No mail holds
/// anything that the owner of the account wrote: whoever registers with the address of
/// somebody else could send a message that way. Only two purposes have a link.
#[tokio::test]
async fn every_purpose_has_its_mail() {
    let site = Site::new().await;
    let mai = site.person("mai").await;
    let mut browser = site.browser(&mai, false).await;
    let setup = json!({ "password": PASSWORD });
    let answer = browser.post(&site, "/me/2fa/setup", setup).await;
    assert_eq!(answer.seen(), (200, ""), "{}", answer.text);
    site.second_factor(&mai).await;
    let off = json!({ "password": PASSWORD, "code": site.code(&mai) });
    let answer = browser.post(&site, "/me/2fa/disable", off).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.text);
    site.second_factor(&mai).await;
    // The code of an hour ago is wrong now; every code comes from another network.
    let code = json!({ "code": site.code(&mai) });
    site.pass(HOUR);
    for n in 1..=10 {
        let mut elsewhere = Browser::new();
        elsewhere.cookies = browser.cookies.clone();
        let answer = elsewhere.post(&site, "/auth/reauth", code.clone()).await;
        assert_eq!(answer.seen(), (403, "auth.mfa_invalid"), "code {n}");
    }
    let mut jobs = site.take_mails().await;
    assert_eq!(jobs.len(), 3, "setup, disable, closed step: {jobs:?}");

    let advert = "Quảng cáo https://ban-hang.example";
    let lan = site.person("lan").await;
    for account in [&mai, &lan] {
        sqlx::query("update identity.users set display_name = $2, bio = $2 where id = $1")
            .bind(account.id.as_uuid())
            .bind(advert)
            .execute(&site.look)
            .await
            .unwrap();
    }
    jobs.push(job(&mai, "password_changed"));
    jobs.push(job(&mai, "reset_password"));
    jobs.push(job(&lan, "verify_email"));
    let mut subjects = Vec::new();
    for payload in jobs {
        let before = site.post.count();
        let object = payload.as_object().expect("an object");
        let mut keys: Vec<&String> = object.keys().collect();
        keys.sort_unstable();
        assert_eq!(keys, ["purpose", "userId"], "{payload}");
        site.work_well(MAIL, payload.clone()).await;
        assert_eq!(site.post.count(), before + 1, "{payload}");
        let purpose = payload["purpose"].as_str().expect("a purpose");
        let to = if purpose == "verify_email" {
            &lan
        } else {
            &mai
        };
        let mail = site.post.to(&to.email).pop().expect("the mail");
        let all = format!("{} {}", mail.subject, mail.text);
        assert!(!all.contains("ban-hang"), "{purpose}: {all}");
        assert!(!mail.subject.chars().any(char::is_control), "{purpose}");
        let links = (
            token_in(&mail, CONFIRM).is_some(),
            token_in(&mail, RESET).is_some(),
        );
        let expected = (purpose == "verify_email", purpose == "reset_password");
        assert_eq!(links, expected, "{purpose}: {all}");
        subjects.push(mail.subject);
    }
    subjects.sort_unstable();
    subjects.dedup();
    assert_eq!(subjects.len(), 6, "one can tell them apart: {subjects:?}");
    whom_no_mail_reaches(&site).await;
}

/// The job decides, not the request: the state may have changed in between.
async fn whom_no_mail_reaches(site: &Site) {
    let before = site.post.count();
    let tokens = "select count(*) from identity.email_tokens where user_id = $1";
    let mai = site.person("mai").await;
    let banned = site.person("tu").await;
    let gone = site.person("binh").await;
    let left = "update identity.users set status = 'deleted', deleted_at = now() where id = $1";
    site.run(left, &gone).await;
    let mut nobody = mai.clone();
    nobody.id = kernel::UserId::new();
    for (account, purpose) in [
        (&mai, "verify_email"),
        (&banned, "reset_password"),
        (&gone, "reset_password"),
        (&gone, "verify_email"),
        (&nobody, "reset_password"),
    ] {
        site.work_well(MAIL, job(account, purpose)).await;
        assert_eq!(site.post.count(), before, "{purpose}");
        assert_eq!(site.count(tokens, account).await, 0, "{purpose}");
    }
    let strange = site.work(MAIL, job(&mai, "hello")).await;
    assert!(matches!(strange, Err(JobError::Permanent(_))));
}
