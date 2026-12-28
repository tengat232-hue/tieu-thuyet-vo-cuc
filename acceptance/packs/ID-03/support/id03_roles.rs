//! ID-03: giving and taking roles.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::net::IpAddr;

use serde_json::{Value, json};

use crate::site::{ALERT, Account, Answer, Browser, Site};

const REASON: &str = "Giúp trả lời độc giả";

async fn put(site: &Site, browser: &mut Browser, target: &Account, roles: &[&str]) -> Answer {
    let body = json!({ "roles": roles, "reason": REASON });
    let path = format!("/admin/users/{}/roles", target.id);
    browser.send(site, "PUT", &path, body).await
}

/// What, who asks, whom it concerns, the roles, the answer.
type Case<'a> = (
    &'a str,
    &'a mut Browser,
    &'a Account,
    &'a [&'a str],
    (u16, &'a str),
);

#[tokio::test]
async fn guards() {
    let site = Site::new().await;
    let (an, phuc, other) = (
        site.person("an").await,
        site.person("phuc").await,
        site.person("phuc").await,
    );
    let (ha, mai) = (site.person("ha").await, site.person("mai").await);
    let mut admin = site.browser(&phuc, true).await;
    let mut owner = site.browser(&an, true).await;
    let mut staff = site.browser(&ha, true).await;
    let forbidden = (403, "auth.forbidden");
    let protected = (403, "auth.owner_protected");
    let invalid = (422, "auth.roles_invalid");
    #[rustfmt::skip]
    let refused: [Case<'_>; 13] = [
        ("own roles",            &mut admin.clone(), &phuc,  &["admin", "staff"],        forbidden),
        ("own roles away",       &mut admin.clone(), &phuc,  &["reader"],                forbidden),
        ("the owner's roles",    &mut admin.clone(), &an,    &["reader"],                protected),
        ("the owner herself",    &mut owner.clone(), &an,    &["reader", "admin"],       protected),
        ("a second owner",       &mut admin.clone(), &mai,   &["reader", "owner"],       invalid),
        ("another admin away",   &mut admin.clone(), &other, &["reader"],                forbidden),
        ("a new admin",          &mut admin.clone(), &mai,   &["reader", "admin"],       forbidden),
        ("staff gives roles",    &mut staff,         &mai,   &["reader", "author"],      forbidden),
        ("an unknown role",      &mut owner.clone(), &mai,   &["reader", "superuser"],   invalid),
        ("no role",              &mut owner.clone(), &mai,   &[],                        invalid),
        ("capital letters",      &mut owner.clone(), &mai,   &["Reader"],                invalid),
        ("rights without staff", &mut owner.clone(), &mai,   &["reader", "staff-support"], invalid),
        ("a bundle alone"      , &mut owner.clone(), &mai,   &["staff-moderation"],      invalid),
    ];
    for (what, browser, target, roles, expected) in refused {
        let before = site.picture(target).await;
        let answer = put(&site, browser, target, roles).await;
        assert_eq!(answer.seen(), expected, "{what}: {}", answer.body);
        if expected == invalid {
            assert_eq!(answer.fields(), ["roles"], "{what}");
        }
        assert_eq!(site.picture(target).await, before, "{what}");
    }
    let nobody = Account {
        id: kernel::UserId::new(),
        ..mai.clone()
    };
    let answer = put(&site, &mut owner, &nobody, &["reader"]).await;
    assert_eq!(answer.seen(), (404, "auth.user_not_found"));

    right_on_the_next_request(&site, &mut admin, &phuc, &mai).await;
    new_admin(&site, &mut owner, &mai).await;
    reasons(&site, &mut admin).await;
    rollback(&site, &mut owner).await;
}

/// The first three numbers of the address.
fn network(address: IpAddr) -> String {
    let address = address.to_string();
    let (network, _) = address.rsplit_once('.').expect("an IPv4 address");
    format!("{network}.0/24")
}

/// `phuc` gives `mai` a bundle, and takes it away again.
async fn right_on_the_next_request(
    site: &Site,
    admin: &mut Browser,
    phuc: &Account,
    mai: &Account,
) {
    let mut browser = site.browser(mai, true).await;
    let path = format!("/admin/users/{}", mai.id);
    assert_eq!(browser.get(site, &path).await.status, 403);
    let bundle = ["reader", "staff", "staff-support"];
    let answer = put(site, admin, mai, &bundle).await;
    assert_eq!(answer.seen(), (204, ""), "{}", answer.body);
    assert_eq!(site.roles(mai).await, bundle);
    assert_eq!(browser.get(site, &path).await.status, 200, "at once");
    let rows: Vec<(Value, Value, String, uuid::Uuid, String, String)> = sqlx::query_as(
        "select before, after, reason, actor_id, target_type, ip_prefix
         from governance.audit_log
         where action = 'admin.roles' and target_id = $1",
    )
    .bind(mai.id.to_string())
    .fetch_all(&site.look)
    .await
    .expect("the audit log");
    let row = (
        json!({ "roles": ["reader"] }),
        json!({ "roles": bundle }),
        REASON.to_owned(),
        phuc.id.as_uuid(),
        "user".to_owned(),
        network(admin.address),
    );
    assert_eq!(rows, [row], "one row");
    assert_eq!(site.events(mai, "admin_added").await, 0);
    let answer = put(site, admin, mai, &["reader"]).await;
    assert_eq!(answer.seen(), (204, ""));
    assert_eq!(browser.get(site, &path).await.status, 403, "gone at once");
}

/// Only the owner makes an admin: one event, one alert, both without a name.
async fn new_admin(site: &Site, owner: &mut Browser, mai: &Account) {
    let alerts = site.jobs(ALERT).await.len();
    let answer = put(site, owner, mai, &["reader", "admin"]).await;
    assert_eq!(answer.seen(), (204, ""), "{}", answer.body);
    assert_eq!(site.roles(mai).await, ["admin", "reader"]);
    assert_eq!(site.events(mai, "admin_added").await, 1);
    let jobs = site.jobs(ALERT).await;
    assert_eq!(jobs.len(), alerts + 1);
    let payload = jobs.last().expect("the alert").clone();
    let sent = site.work(ALERT, vec![payload]).await;
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("admin_added"), "{}", sent[0]);
    for secret in [&mai.handle, &mai.email, &mai.id.to_string()] {
        assert!(!sent[0].contains(secret), "{}", sent[0]);
    }
    // Who is an admin already is not added again.
    let answer = put(site, owner, mai, &["admin"]).await;
    assert_eq!(answer.seen(), (204, ""));
    assert_eq!(site.events(mai, "admin_added").await, 1);
    assert_eq!(put(site, owner, mai, &["reader"]).await.seen(), (204, ""));
}

/// 3 to 300 characters, counted without the spaces around them.
async fn reasons(site: &Site, admin: &mut Browser) {
    let mai = site.person("mai").await;
    let path = format!("/admin/users/{}/roles", mai.id);
    for (length, right) in [(0, false), (2, false), (3, true), (300, true), (301, false)] {
        let before = site.picture(&mai).await;
        let reason = format!("  {} ", "ộ".repeat(length));
        let body = json!({ "roles": ["reader", "author"], "reason": reason });
        let answer = admin.send(site, "PUT", &path, body).await;
        if right {
            assert_eq!(answer.seen(), (204, ""), "{length}");
        } else {
            assert_eq!(answer.seen(), (422, "auth.reason_invalid"), "{length}");
            assert_eq!(answer.fields(), ["reason"], "{length}");
            assert_eq!(site.picture(&mai).await, before, "{length}");
        }
    }
    // A code from 10 minutes ago is fresh, one second later it is not.
    let mai = site.person("mai").await;
    site.pass(600);
    let answer = put(site, admin, &mai, &["reader", "author"]).await;
    assert_eq!(answer.seen(), (204, ""));
    site.pass(1);
    let before = site.picture(&mai).await;
    let answer = put(site, admin, &mai, &["reader"]).await;
    assert_eq!(answer.seen(), (403, "auth.mfa_required"));
    assert_eq!(site.picture(&mai).await, before);
}

/// The audit row cannot be written: then there is no new admin, no event and no alert.
async fn rollback(site: &Site, owner: &mut Browser) {
    let mai = site.person("mai").await;
    sqlx::raw_sql(
        "alter table governance.audit_log add constraint acc_full check (false) not valid",
    )
    .execute(&site.look)
    .await
    .expect("close the audit log");
    let fresh = "update identity.sessions set mfa_at = mfa_at + interval '5 minutes'
              where user_id in (select id from identity.users where is_owner or id = $1)";
    site.run(fresh, &mai).await;
    let before = site.picture(&mai).await;
    let answer = put(site, owner, &mai, &["admin"]).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    assert_eq!(site.picture(&mai).await, before);
}
