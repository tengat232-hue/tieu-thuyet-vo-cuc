//! `deletion`: leaving, coming back within 30 days, and what is left afterwards.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-02/`.
use identity::api::users_public;
use platform::jobs::JobError;
use serde_json::json;
use tokio::task::JoinSet;

use crate::site::{
    Account, Answer, BAD, Browser, DAY, FINISH, GONE, HOUR, LIMIT, LIMITED, NEW, PASSWORD, SESSION,
    Site, WRONG, form, hex, stored_hash,
};

const LEFT: (u16, &str) = (202, "");

async fn leave(site: &Site, browser: &mut Browser, password: &str, code: Option<&str>) -> Answer {
    let body = match code {
        Some(code) => json!({ "password": password, "code": code }),
        None => json!({ "password": password }),
    };
    browser.send(site, "DELETE", "/me", body).await
}

/// Leaves with the right password.
async fn gone(site: &Site, account: &Account) {
    let mut browser = site.browser(account, false).await;
    let answer = leave(site, &mut browser, PASSWORD, None).await;
    assert_eq!(answer.seen(), LEFT, "{}", answer.text);
}

/// Whom the event was sent about, sorted.
async fn told(site: &Site) -> Vec<String> {
    let mut all: Vec<String> = site
        .jobs(GONE)
        .await
        .iter()
        .map(|job| job["data"]["userId"].as_str().expect("an id").to_owned())
        .collect();
    all.sort_unstable();
    all
}

fn ids(accounts: &[&Account]) -> Vec<String> {
    let mut ids: Vec<String> = accounts
        .iter()
        .map(|account| account.id.as_uuid().to_string())
        .collect();
    ids.sort_unstable();
    ids
}

#[tokio::test]
async fn return_window() {
    let site = Site::new().await;
    let binh = site.person("binh").await;
    let mut here = site.browser(&binh, false).await;
    let mut there = site.browser(&binh, false).await;
    assert!(!there.is_guest(&site).await);
    let old = here.clone();
    for purpose in ["verify_email", "reset_password"] {
        site.plant_token(&binh, purpose, HOUR).await;
    }
    let answer = leave(&site, &mut here, PASSWORD, None).await;
    assert_eq!(answer.seen(), LEFT, "{}", answer.text);
    assert!(!here.cookies.contains_key(SESSION), "the cookie is gone");
    for browser in [&mut there, &mut old.clone()] {
        assert!(browser.is_guest(&site).await, "all sessions end at once");
    }
    let links = "select count(*) from identity.email_tokens where user_id = $1";
    assert_eq!(site.count(links, &binh).await, 0, "all links end at once");
    let deleted = ("deleted".to_owned(), true, true);
    assert_eq!(site.state_of(&binh).await, deleted);

    // An hour later, and at the last second of the 30 days. The job has run and done nothing.
    let active = ("active".to_owned(), true, false);
    for seconds in [HOUR, 30 * DAY] {
        gone_again(&site, &binh).await;
        site.pass(seconds);
        site.finish().await;
        let mut browser = Browser::new();
        let answer = browser.login(&site, &binh.email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""), "{seconds} s: {}", answer.text);
        assert_eq!(site.state_of(&binh).await, active, "{seconds} s");
        let me = browser.me(&site).await.body;
        assert_eq!(me["displayName"], "binh", "everything is back");
        assert_eq!(me["handle"], binh.handle.as_str());
        // Whoever has come back is not deleted later.
        site.pass(31 * DAY);
        site.finish().await;
        assert_eq!(site.state_of(&binh).await, active, "{seconds} s");
        assert!(told(&site).await.is_empty(), "an event for nobody");
    }

    // One second more: nobody comes back, also before the job has run.
    gone_again(&site, &binh).await;
    site.pass(30 * DAY + 1);
    let answer = Browser::new().login(&site, &binh.email, PASSWORD).await;
    assert_eq!(answer.seen(), BAD);
    assert_eq!(site.state_of(&binh).await, deleted);
    assert!(told(&site).await.is_empty(), "the event waits for the job");
    site.finish().await;
    assert_eq!(told(&site).await, ids(&[&binh]));
    let end = site.picture(&binh).await;
    site.finish().await;
    site.pass(40 * DAY);
    site.finish().await;
    assert_eq!(site.picture(&binh).await, end, "the job again");
    assert_eq!(told(&site).await.len(), 1, "one event");
    let answer = Browser::new().login(&site, &binh.email, PASSWORD).await;
    assert_eq!(answer.seen(), BAD);

    // It runs by itself, at least once a day.
    let schedules = site.state.registry.schedules();
    let own: Vec<_> = schedules.iter().filter(|s| s.kind == FINISH).collect();
    assert_eq!(own.len(), 1);
    let often = own[0].every.is_some_and(|t| t.as_secs() <= DAY);
    assert!(often || own[0].cron_utc.is_some(), "{:?}", own[0]);
}

/// Leaves, if the account is there at all.
async fn gone_again(site: &Site, account: &Account) {
    if site.state_of(account).await.0 == "active" {
        gone(site, account).await;
    }
}

#[tokio::test]
async fn who_may_leave() {
    let site = Site::new().await;
    let body = json!({ "password": PASSWORD });
    let answer = Browser::new().send(&site, "DELETE", "/me", body).await;
    assert_eq!(answer.seen(), (401, "auth.required"));

    // The owner, whatever she sends.
    let an = site.person("an").await;
    let mut browser = site.browser(&an, true).await;
    let before = site.picture(&an).await;
    let code = site.code(&an);
    for (password, code) in [(PASSWORD, Some(code.as_str())), (WRONG, None)] {
        let answer = leave(&site, &mut browser, password, code).await;
        assert_eq!(answer.seen(), (403, "auth.owner_protected"));
        assert_eq!(site.picture(&an).await, before);
    }
    assert!(!browser.is_guest(&site).await);

    // With a second factor the password is not enough. A missing code is no wrong one.
    let ha = site.person("ha").await;
    let mut browser = site.browser(&ha, true).await;
    let before = site.picture(&ha).await;
    let code = site.code(&ha);
    let answer = leave(&site, &mut browser, WRONG, Some(&code)).await;
    assert_eq!(answer.seen(), BAD);
    let answer = leave(&site, &mut browser, PASSWORD, None).await;
    assert_eq!(answer.seen(), (403, "auth.mfa_invalid"));
    assert_eq!(site.picture(&ha).await, before, "nothing changed");
    let wrong = if code == "000000" { "000001" } else { "000000" };
    let answer = leave(&site, &mut browser, PASSWORD, Some(wrong)).await;
    assert_eq!(answer.seen(), (403, "auth.mfa_invalid"));
    let failures = "select mfa_failures::bigint from identity.users where id = $1";
    assert_eq!(site.count(failures, &ha).await, 1, "it counts (ID-03)");
    let answer = leave(&site, &mut browser, PASSWORD, Some(&code)).await;
    assert_eq!(answer.seen(), LEFT, "{}", answer.text);

    // A stolen session is no place to guess the password.
    let mai = site.person("mai").await;
    let mut browser = site.browser(&mai, false).await;
    for _ in 0..5 {
        let answer = leave(&site, &mut browser, WRONG, None).await;
        assert_eq!(answer.seen(), BAD);
    }
    let answer = leave(&site, &mut browser, PASSWORD, None).await;
    assert_eq!(answer.seen(), LIMITED);
    assert_eq!(site.state_of(&mai).await.0, "active");
    sanctions_stay(&site).await;
}

/// The sanction comes while the session is still in the cache of this process. Leaving does
/// not lift it, and coming back brings it back.
async fn sanctions_stay(site: &Site) {
    for (set, code) in [
        ("status = 'banned'", "auth.banned"),
        (
            "status = 'suspended', suspended_until = '2027-02-01T00:00:00Z'",
            "auth.suspended",
        ),
        ("status = 'suspended'", "auth.suspended"),
    ] {
        let person = site.person("binh").await;
        let mut browser = site.browser(&person, false).await;
        assert!(!browser.is_guest(site).await, "the session is cached");
        let sql = format!("update identity.users set {set} where id = $1");
        site.run(&sql, &person).await;
        let end = "select count(*) from identity.users
                   where id = $1 and suspended_until = '2027-02-01T00:00:00Z'";
        let ends = site.count(end, &person).await;
        let answer = leave(site, &mut browser, PASSWORD, None).await;
        assert_eq!(answer.seen(), LEFT, "{set}: {}", answer.text);
        let (status, _, left) = site.state_of(&person).await;
        assert!(left, "{set}: the time of the deletion");
        if code == "auth.banned" {
            assert_eq!(status, "banned");
        }
        assert_eq!(site.count(end, &person).await, ends, "{set}: its end");
        site.pass(60);
        let mut back = Browser::new();
        let answer = back.login(site, &person.email, PASSWORD).await;
        assert_eq!(answer.seen(), (403, code), "{set}");
        assert!(!back.cookies.contains_key(SESSION), "{set}");
        let (status, _, _) = site.state_of(&person).await;
        assert!(code.ends_with(status.as_str()), "{set}: {status}");
    }
}

/// How many rows of the three schemas hold this text, in any column. The tables come from the
/// database, so a new one is searched without a change here.
async fn found(site: &Site, text: &str) -> Vec<String> {
    let tables: Vec<(String, String)> = sqlx::query_as(
        "select table_schema::text, table_name::text from information_schema.tables
         where table_schema in ('identity', 'platform', 'governance')
             and table_type = 'BASE TABLE' order by 1, 2",
    )
    .fetch_all(&site.look)
    .await
    .expect("the tables");
    assert!(tables.len() > 10, "{tables:?}");
    let mut places = Vec::new();
    for (schema, table) in tables {
        let sql = format!(
            "select count(*) from \"{schema}\".\"{table}\" t
             where strpos(lower(t::text), lower($1)) > 0"
        );
        let rows: i64 = sqlx::query_scalar(&sql)
            .bind(text)
            .fetch_one(&site.look)
            .await
            .unwrap_or_else(|e| panic!("{table}: {e}"));
        if rows > 0 {
            places.push(format!("{schema} {table}"));
        }
    }
    places
}

#[tokio::test]
async fn nothing_left_in_schema() {
    let site = Site::new().await;
    let binh = site.person("binh").await;
    let mai = site.person("mai").await;
    let (name, bio) = ("Bình Nguyễn Văn", "Tôi sống ở Đà Lạt.");
    let mut browser = site.browser(&binh, false).await;
    let body = json!({ "displayName": name, "bio": bio });
    let answer = browser.send(&site, "PATCH", "/me", body).await;
    assert_eq!(answer.seen(), (200, ""), "{}", answer.text);
    let reset = site.reset_token(&binh).await;
    let verify = site.plant_token(&binh, "verify_email", HOUR).await;
    for person in [&binh, &mai] {
        site.second_factor(person).await;
        site.run(
            "update identity.users set mfa_last_step = 60, mfa_failures = 10,
                 mfa_locked_at = now(), avatar_media_id = id where id = $1",
            person,
        )
        .await;
    }
    let hash: String =
        sqlx::query_scalar("select password_hash from identity.credentials where user_id = $1")
            .bind(binh.id.as_uuid())
            .fetch_one(&site.look)
            .await
            .expect("the password");
    let version = "select password_version::bigint from identity.users where id = $1";
    let before = site.count(version, &binh).await;
    let others = site.picture(&mai).await;
    let traces = [
        binh.email.clone(),
        name.to_owned(),
        bio.to_owned(),
        binh.handle.clone(),
        hex(&stored_hash(&reset)),
        hex(&stored_hash(&verify)),
    ];
    for trace in &traces {
        assert!(!found(&site, trace).await.is_empty(), "{trace}");
    }

    // The step is closed, so she leaves through the table. The route has its own tests.
    sqlx::query("update identity.users set status = 'deleted', deleted_at = $2 where id = $1")
        .bind(binh.id.as_uuid())
        .bind(site.now().as_offset())
        .execute(&site.look)
        .await
        .unwrap();
    site.pass(30 * DAY + 1);
    site.finish().await;
    for trace in &traces {
        assert_eq!(found(&site, trace).await, Vec::<String>::new(), "{trace}");
    }
    let left = "select (select count(*) from identity.credentials where user_id = $1)
        + (select count(*) from identity.email_tokens where user_id = $1)
        + (select count(*) from identity.recovery_codes where user_id = $1)
        + (select count(*) from identity.sessions where user_id = $1)";
    assert_eq!(site.count(left, &binh).await, 0, "password, tokens, codes");
    assert_eq!(found(&site, &hash).await.len(), 1, "that of mai stays");
    let clean = "select count(*) from identity.users where id = $1 and email is null
        and email_verified_at is null and avatar_media_id is null and bio = ''
        and totp_secret_enc is null and totp_enabled_at is null and mfa_key_id is null
        and mfa_last_step is null and mfa_locked_at is null and mfa_failures = 0
        and status = 'deleted' and deleted_at is not null";
    assert_eq!(site.count(clean, &binh).await, 1, "nothing of the factor");
    let after = site.count(version, &binh).await;
    assert!(after > before, "an old device is known no longer");
    the_new_handle(&site, &binh).await;

    // Nobody else has lost anything, and one job was added: the event.
    let now = site.picture(&mai).await;
    for (now, then) in now.lines().zip(others.lines()).take(4) {
        assert_eq!(now, then, "a row of mai");
    }
    let jobs = site.jobs(GONE).await;
    assert_eq!(jobs.len(), 1);
    let data = json!({ "userId": binh.id.as_uuid() });
    assert_eq!(jobs[0]["data"], data, "the event names the id only");

    // Address and handle are free again.
    let body = form(&binh.email, &binh.handle, NEW);
    let answer = Browser::new().post(&site, "/auth/register", body).await;
    assert_eq!(answer.seen(), (201, ""), "{}", answer.text);
}

/// `deleted-` and eight random characters, and the name that everybody sees.
async fn the_new_handle(site: &Site, account: &Account) {
    let mut conn = site.look.acquire().await.expect("a connection");
    let public = users_public(&mut conn, &[account.id])
        .await
        .expect("the public name");
    assert_eq!(public[0].display_name, "Tài khoản đã xóa");
    let handle = &public[0].handle;
    let random = handle.strip_prefix("deleted-").expect("the new handle");
    assert_eq!(random.len(), 8, "{handle}");
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    assert!(random.chars().all(plain), "{handle}");
    let id = account.id.as_uuid().simple().to_string();
    assert!(!id.contains(random), "{handle} is a part of the id");
}

async fn refuse(site: &Site, on: &str, when: &str) {
    let sql = format!(
        "create function public.acc_refuse() returns trigger language plpgsql
             as $$ begin raise exception 'the test says no'; end $$;
         create trigger acc_refuse before {on}
             for each row when ({when}) execute function public.acc_refuse()"
    );
    sqlx::raw_sql(&sql).execute(&site.look).await.unwrap();
}

async fn allow(site: &Site) {
    sqlx::raw_sql("drop function public.acc_refuse() cascade")
        .execute(&site.look)
        .await
        .unwrap();
}

/// Either all of an account goes, and the event is sent, or nothing. What fails is tried
/// again, and one account does not hold up the others.
#[tokio::test]
async fn all_or_nothing() {
    let site = Site::new().await;
    let binh = site.person("binh").await;
    let mai = site.person("mai").await;
    let lan = site.person("lan").await;
    let tu = site.person("tu").await;
    for person in [&binh, &mai, &lan] {
        gone(&site, person).await;
        site.pass(1);
    }
    // A banned account leaves as well, and stays banned.
    sqlx::query("update identity.users set deleted_at = $2 where id = $1")
        .bind(tu.id.as_uuid())
        .bind(site.now().as_offset())
        .execute(&site.look)
        .await
        .unwrap();
    site.pass(30 * DAY + 1);

    // The event cannot be sent.
    refuse(&site, "insert on platform.jobs", "new.kind = 'acc.gone'").await;
    let before = site.picture(&binh).await;
    let result = site.work(FINISH, json!({})).await;
    assert!(matches!(result, Err(JobError::Retry(_))));
    assert_eq!(site.picture(&binh).await, before, "half a deletion");
    allow(&site).await;

    // One account cannot be changed. It is the one that waits longest.
    let only = format!("old.id = '{}'", binh.id.as_uuid());
    refuse(&site, "update on identity.users", &only).await;
    let result = site.work(FINISH, json!({})).await;
    assert!(matches!(result, Err(JobError::Retry(_))), "not all is done");
    let now = site.picture(&binh).await;
    assert_eq!(now.lines().next(), before.lines().next());
    assert_eq!(told(&site).await, ids(&[&mai, &lan, &tu]));
    allow(&site).await;

    // Two workers at once: the last one goes, and its event is sent once.
    let mut running = JoinSet::new();
    let handlers = site.state.registry.job_handlers();
    let handler = handlers.iter().find(|job| job.kind == FINISH);
    let handler = handler.expect("the handler").handler;
    for _ in 0..4 {
        running.spawn(handler(site.context(), json!({})));
    }
    let done = tokio::time::timeout(LIMIT, running.join_all())
        .await
        .expect("the jobs end");
    assert!(done.iter().all(Result::is_ok));
    assert_eq!(told(&site).await, ids(&[&binh, &mai, &lan, &tu]));
    let empty = "select count(*) from identity.users where id = $1 and email is null";
    for person in [&binh, &mai, &lan, &tu] {
        assert_eq!(site.count(empty, person).await, 1, "{}", person.handle);
    }
    assert_eq!(site.state_of(&tu).await.0, "banned", "still banned");
}
