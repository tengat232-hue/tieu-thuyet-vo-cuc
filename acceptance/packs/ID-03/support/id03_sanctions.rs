//! ID-03: suspending and banning, who may act on whom, and access that ends at once.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::time::Duration;

use identity::api::SanctionKind::{Ban, Suspend};
use identity::api::{SanctionKind, apply_sanction, forget_user, lift_sanction};
use kernel::{Actor, AppError, Ctx, Timestamp};
use serde_json::{Value, json};
use sqlx::Acquire;
use tokio::task::JoinSet;

use crate::site::{Account, Browser, END, LIMIT, Site, answer};

/// What somebody does to an account.
#[derive(Clone, Copy, Debug)]
enum Act {
    /// For two hours.
    Hours,
    /// Until somebody lifts it.
    Open,
    Ban,
    Lift,
}

const ALL: [Act; 4] = [Act::Hours, Act::Open, Act::Ban, Act::Lift];

/// In a transaction of its own, like every caller; the cache is cleared after the commit. It
/// is committed after a refusal as well: a refusal must not lean on the caller's rollback.
async fn act(site: &Site, ctx: &Ctx, target: &Account, act: Act) -> Result<(), AppError> {
    let mut conn = site.state.db.acquire().await.expect("a connection");
    let mut tx = conn.begin().await.expect("a transaction");
    let two_hours = site.now().add(Duration::from_secs(7_200));
    let result = match act {
        Act::Hours => apply_sanction(&mut tx, ctx, target.id, Suspend, Some(two_hours)).await,
        Act::Open => apply_sanction(&mut tx, ctx, target.id, Suspend, None).await,
        Act::Ban => apply_sanction(&mut tx, ctx, target.id, Ban, None).await,
        Act::Lift => lift_sanction(&mut tx, ctx, target.id).await,
    };
    tx.commit().await.expect("commit");
    forget_user(target.id);
    result
}

fn seen(result: Result<(), AppError>) -> (u16, &'static str) {
    result.map_or_else(|e| (e.status, e.code), |()| (0, ""))
}

const DONE: (u16, &str) = (0, "");
const REFUSED: (u16, &str) = (422, "auth.sanction_invalid");
const FORBIDDEN: (u16, &str) = (403, "auth.forbidden");
const OWNER: (u16, &str) = (403, "auth.owner_protected");

/// `suspended for 2 h`, or the bare state.
async fn state(site: &Site, account: &Account) -> String {
    let (status, until): (String, Option<time::OffsetDateTime>) =
        sqlx::query_as("select status, suspended_until from identity.users where id = $1")
            .bind(account.id.as_uuid())
            .fetch_one(&site.look)
            .await
            .expect("the account");
    let left = until.map(|t| (t - site.now().as_offset()).whole_seconds());
    match left {
        Some(seconds) => format!("{status} {seconds}"),
        None => status,
    }
}

/// DOMAIN section 3.1, written out. A dash: refused, and nothing changes.
#[rustfmt::skip]
const TABLE: [(&str, &str, [&str; 4]); 8] = [
    // the account           how it got there          2 hours           open         ban       lift
    ("unverified",           "status = 'unverified'",  ["-",             "-",         "-",      "-"]),
    ("active",               "status = 'active'",      ["suspended 7200", "suspended", "banned", "-"]),
    ("suspended",            "status = 'suspended', suspended_until = $2 + interval '1 hour'",
                                                       ["suspended 7200", "suspended", "banned", "active"]),
    ("suspended for ever",   "status = 'suspended'",   ["suspended 7200", "suspended", "banned", "active"]),
    ("suspended until now",  "status = 'suspended', suspended_until = $2",
                                                       ["suspended 7200", "suspended", "banned", "active"]),
    ("banned",               "status = 'banned'",      ["-",             "-",         "-",      "active"]),
    ("deleted",              "status = 'deleted', deleted_at = $2",
                                                       ["-",             "-",         "-",      "-"]),
    ("banned and leaving",   "status = 'banned', deleted_at = $2",
                                                       ["-",             "-",         "-",      "-"]),
];

#[tokio::test]
async fn state_table() {
    let site = Site::new().await;
    let phuc = site.person("phuc").await;
    let ctx = site.ctx(&phuc).await;
    for (name, set, results) in TABLE {
        for (what, expected) in ALL.into_iter().zip(results) {
            let binh = site.person("binh").await;
            // `$2` stands in every statement, so that its type is known.
            let sql = format!(
                "update identity.users set updated_at = $2::timestamptz, {} where id = $1",
                set.replace("$2", "$2::timestamptz")
            );
            sqlx::query(&sql)
                .bind(binh.id.as_uuid())
                .bind(site.now().as_offset())
                .execute(&site.look)
                .await
                .expect("set the state");
            site.browser(&binh, false).await;
            let before = site.picture(&binh).await;
            let result = seen(act(&site, &ctx, &binh, what).await);
            if expected == "-" {
                assert_eq!(result, REFUSED, "{name}: {what:?}");
                assert_eq!(site.picture(&binh).await, before, "{name}: {what:?}");
                continue;
            }
            assert_eq!(result, DONE, "{name}: {what:?}");
            assert_eq!(state(&site, &binh).await, expected, "{name}: {what:?}");
            let sessions = "select count(*) from identity.sessions where user_id = $1";
            let left = i64::from(matches!(what, Act::Lift));
            assert_eq!(site.count(sessions, &binh).await, left, "{name}: {what:?}");
        }
    }
    times_that_do_not_fit(&site, &ctx).await;
    ends_to_the_second(&site, &ctx).await;
    late_job(&site, &ctx).await;
}

/// A suspension ends in the future, and a ban has no end.
async fn times_that_do_not_fit(site: &Site, ctx: &Ctx) {
    let binh = site.person("binh").await;
    let before = site.picture(&binh).await;
    let second = Duration::from_secs(1);
    let past = Timestamp::from_offset(site.now().as_offset() - second);
    let cases: [(SanctionKind, Timestamp); 3] = [
        (Suspend, past),
        (Suspend, site.now()),
        (Ban, site.now().add(second)),
    ];
    for (kind, until) in cases {
        let mut conn = site.state.db.acquire().await.expect("a connection");
        let error = apply_sanction(&mut conn, ctx, binh.id, kind, Some(until))
            .await
            .expect_err("refused");
        assert_eq!((error.status, error.code), REFUSED, "{kind:?}");
        let fields = error.fields.expect("fields");
        assert!(fields.contains_key("until"), "{kind:?}: {fields:?}");
        assert_eq!(site.picture(&binh).await, before, "{kind:?}");
    }
    let mut conn = site.state.db.acquire().await.expect("a connection");
    let soon = site.now().add(second);
    apply_sanction(&mut conn, ctx, binh.id, Suspend, Some(soon))
        .await
        .expect("one second is a suspension");
    let nobody = Account {
        id: kernel::UserId::new(),
        ..binh
    };
    drop(conn);
    for what in ALL {
        let unknown = seen(act(site, ctx, &nobody, what).await);
        assert_eq!(unknown, (404, "auth.user_not_found"), "{what:?}");
    }
}

/// Nobody ran the job, and the account is back in the second that was said.
async fn ends_to_the_second(site: &Site, ctx: &Ctx) {
    let binh = site.person("binh").await;
    assert_eq!(seen(act(site, ctx, &binh, Act::Hours).await), DONE);
    let (jobs, right): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where run_at = $2)
         from platform.jobs where kind = $1 and payload->>'userId' = $3",
    )
    .bind(END)
    .bind(site.now().add(Duration::from_secs(7_200)).as_offset())
    .bind(binh.id.to_string())
    .fetch_one(&site.look)
    .await
    .expect("the jobs");
    assert_eq!((jobs, right), (1, 1), "one job, at the end");
    site.pass(7_199);
    let early = Browser::new().login(site, &binh).await;
    assert_eq!(early.seen(), (403, "auth.suspended"));
    site.pass(1);
    let mut browser = Browser::new();
    let back = browser.login(site, &binh).await;
    assert_eq!(back.seen(), (200, ""), "{}", back.body);
    assert_eq!(browser.who(site).await["guest"], false);
}

/// The job looks at the account, not at what was true when it was made. It has the real
/// clock of the worker, so the times here count from now.
async fn late_job(site: &Site, ctx: &Ctx) {
    let binh = site.person("binh").await;
    assert_eq!(seen(act(site, ctx, &binh, Act::Hours).await), DONE);
    let payloads = site.jobs(END).await;
    let job = payloads.last().expect("the job").clone();
    #[rustfmt::skip]
    let cases = [
        ("status = 'suspended', suspended_until = now() + interval '1 hour'",   false),
        ("status = 'suspended', suspended_until = null",                        false),
        ("status = 'banned', suspended_until = null",                           false),
        ("status = 'banned', suspended_until = now() - interval '1 hour'",      false),
        ("status = 'deleted', deleted_at = now(), suspended_until = now() - interval '1 hour'",
                                                                                false),
        ("status = 'suspended', deleted_at = null, suspended_until = now() - interval '1 hour'",
                                                                                true),
    ];
    for (set, ends) in cases {
        let sql = format!("update identity.users set {set} where id = $1");
        site.run(&sql, &binh).await;
        let row = "select u::text from identity.users u where id = $1";
        let mut before = String::new();
        for run in ["before", "after"] {
            let now: String = sqlx::query_scalar(row)
                .bind(binh.id.as_uuid())
                .fetch_one(&site.look)
                .await
                .expect("the account");
            if run == "before" {
                before = now;
                site.work(END, vec![job.clone(), job.clone()]).await;
            } else if !ends {
                assert_eq!(now, before, "{set}");
            }
        }
        if ends {
            assert_eq!(state(site, &binh).await, "active");
        }
    }
}

/// Who may act on whom. `y`: yes, `-`: `auth.forbidden`, `o`: the owner is protected.
/// The columns are the targets, the owner last; oneself is always refused.
#[rustfmt::skip]
const WHOM: [(&str, &str, [&str; 6]); 5] = [
    // who    what        binh  chi  vy   khoa phuc an
    ("ha",   "suspend", ["y",  "y", "-", "-", "-", "o"]),
    ("khoa", "suspend", ["y",  "y", "-", "-", "-", "o"]),
    ("ha",   "ban",     ["-",  "-", "-", "-", "-", "-"]),
    ("phuc", "both",    ["y",  "y", "y", "y", "-", "o"]),
    ("an",   "both",    ["y",  "y", "y", "y", "y", "o"]),
];

/// There is room for one owner in the table.
async fn nobody_owns(site: &Site) {
    sqlx::query("update identity.users set is_owner = false")
        .execute(&site.look)
        .await
        .expect("make room");
}

#[tokio::test]
async fn who_may_act_on_whom() {
    let site = Site::new().await;
    for (actor, what, row) in WHOM {
        nobody_owns(&site).await;
        let actor = site.person(actor).await;
        let ctx = site.ctx(&actor).await;
        for (target, may) in ["binh", "chi", "vy", "khoa", "phuc", "an"]
            .into_iter()
            .zip(row)
        {
            // There is one owner, and nobody is tried on themselves here.
            if target == "an" && actor.handle.starts_with("an_") {
                continue;
            }
            let target = site.person(target).await;
            let expected = match may {
                "y" => DONE,
                "o" => OWNER,
                _ => FORBIDDEN,
            };
            let acts: &[Act] = match what {
                "suspend" => &[Act::Hours, Act::Lift],
                "ban" => &[Act::Ban],
                _ => &[Act::Hours, Act::Lift, Act::Ban, Act::Lift],
            };
            for what in acts {
                let before = site.picture(&target).await;
                let result = seen(act(&site, &ctx, &target, *what).await);
                assert_eq!(
                    result, expected,
                    "{} {what:?} {}",
                    actor.handle, target.handle
                );
                if expected != DONE {
                    assert_eq!(site.picture(&target).await, before, "{}", target.handle);
                }
            }
        }
        let before = site.picture(&actor).await;
        for what in ALL {
            let result = seen(act(&site, &ctx, &actor, what).await);
            assert_eq!(result.0, 403, "{} on themselves", actor.handle);
            assert_eq!(site.picture(&actor).await, before, "{}", actor.handle);
        }
    }

    // Support staff do not open what an admin has closed, and readers and guests do nothing.
    let (ha, tu) = (site.person("ha").await, site.person("tu").await);
    let (binh, mai) = (site.person("binh").await, site.person("mai").await);
    let guest = Ctx {
        actor: Actor::Guest { device: None },
        ..site.ctx(&binh).await
    };
    let before = (site.picture(&tu).await, site.picture(&mai).await);
    let staff = site.ctx(&ha).await;
    assert_eq!(seen(act(&site, &staff, &tu, Act::Lift).await), FORBIDDEN);
    let reader = site.ctx(&binh).await;
    for what in ALL {
        assert_eq!(seen(act(&site, &reader, &mai, what).await), FORBIDDEN);
        let result = seen(act(&site, &guest, &mai, what).await);
        assert_eq!(result, (401, "auth.required"), "{what:?}");
    }
    let after = (site.picture(&tu).await, site.picture(&mai).await);
    assert_eq!(after, before);
}

/// No request that starts after the ban succeeds, whatever was cached or under way.
#[tokio::test]
async fn immediate() {
    let site = Site::new().await;
    let phuc = site.person("phuc").await;
    let ctx = site.ctx(&phuc).await;
    let sessions = "select count(*) from identity.sessions where user_id = $1";
    for round in 0..50 {
        let binh = site.person("binh").await;
        let mut browsers = [
            site.browser(&binh, false).await,
            site.browser(&binh, false).await,
        ];
        for browser in &mut browsers {
            assert_eq!(browser.who(&site).await["guest"], false);
            let seen = browser.post(&site, "/acc/change", Value::Null).await;
            assert_eq!(seen.seen(), (204, ""));
        }
        let mut conn = site.state.db.acquire().await.expect("a connection");
        let mut tx = conn.begin().await.expect("a transaction");
        apply_sanction(&mut tx, &ctx, binh.id, Ban, None)
            .await
            .expect("ban");
        let inside: i64 = sqlx::query_scalar(sessions)
            .bind(binh.id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .expect("count");
        assert_eq!(inside, 0, "the sessions end in the same transaction");
        assert_eq!(site.count(sessions, &binh).await, 2, "and not before it");
        // The old state is loaded once more while the ban is not committed.
        forget_user(binh.id);
        for browser in &mut browsers {
            assert_eq!(browser.who(&site).await["guest"], false);
        }
        let mut under_way = JoinSet::new();
        for browser in browsers.iter().cycle().take(8) {
            let request = browser.request("GET", "/acc/who", &Value::Null);
            under_way.spawn(answer(site.router.clone(), request));
        }
        tokio::task::yield_now().await;
        tx.commit().await.expect("commit");
        forget_user(binh.id);
        for browser in &mut browsers {
            assert_eq!(browser.who(&site).await["guest"], true, "round {round}");
            let seen = browser.post(&site, "/acc/change", Value::Null).await;
            assert_eq!(seen.seen(), (401, "auth.required"), "round {round}");
        }
        tokio::time::timeout(LIMIT, under_way.join_all())
            .await
            .expect("the requests end");
        for browser in &mut browsers {
            let who = browser.who(&site).await;
            assert_eq!(who["guest"], true, "round {round}: a late loader");
        }
    }
    between_password_and_code(&site, &ctx).await;
}

/// The ban comes after the right password and before the code.
async fn between_password_and_code(site: &Site, ctx: &Ctx) {
    for (what, expected) in [(Act::Ban, "auth.banned"), (Act::Hours, "auth.suspended")] {
        let ha = site.person("ha").await;
        let mut browser = Browser::new();
        let ticket = browser.ticket(site, &ha).await;
        assert_eq!(seen(act(site, ctx, &ha, what).await), DONE);
        let body = json!({ "mfaTicket": ticket, "code": site.code(&ha) });
        let answer = browser.post(site, "/auth/login/2fa", body).await;
        assert_eq!(answer.seen(), (403, expected));
        assert_eq!(browser.who(site).await["guest"], true);
    }
    // A suspension that is over again before the code comes stops nobody.
    let ha = site.person("ha").await;
    let mut browser = Browser::new();
    let ticket = browser.ticket(site, &ha).await;
    let soon = site.now().add(Duration::from_secs(60));
    let mut conn = site.state.db.acquire().await.expect("a connection");
    apply_sanction(&mut conn, ctx, ha.id, Suspend, Some(soon))
        .await
        .expect("suspend");
    drop(conn);
    forget_user(ha.id);
    site.pass(60);
    let body = json!({ "mfaTicket": ticket, "code": site.code(&ha) });
    let answer = browser.post(site, "/auth/login/2fa", body).await;
    assert_eq!(answer.seen(), (204, ""), "{}", answer.body);
}

/// Nothing of a sanction stays when its transaction fails.
#[tokio::test]
async fn rollback_leaves_nothing() {
    let site = Site::new().await;
    let phuc = site.person("phuc").await;
    let ctx = site.ctx(&phuc).await;
    let binh = site.person("binh").await;
    let mut browser = site.browser(&binh, false).await;
    let before = site.picture(&binh).await;
    let mut conn = site.state.db.acquire().await.expect("a connection");
    let mut tx = conn.begin().await.expect("a transaction");
    let end = site.now().add(Duration::from_secs(60));
    apply_sanction(&mut tx, &ctx, binh.id, Suspend, Some(end))
        .await
        .expect("suspend");
    tx.rollback().await.expect("roll back");
    assert_eq!(site.picture(&binh).await, before);
    assert_eq!(browser.who(&site).await["guest"], false);
}
