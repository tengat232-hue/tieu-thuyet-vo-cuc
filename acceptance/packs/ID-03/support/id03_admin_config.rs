//! ID-03: settings and flags. Every change is one audit row with the old and the new value.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use governance::api::{Flag, SettingKey, enabled, setting};
use serde_json::{Value, json};

use crate::desk::{Desk, LIMIT};

const REASON: &str = "Thử một giá trị khác";
const BAD_VALUE: (u16, &str) = (422, "governance.bad_setting");
const BAD_REASON: (u16, &str) = (422, "governance.bad_reason");
const DONE: (u16, &str) = (204, "");

/// Values that fit and values that do not: both limits, one past each, and wrong types.
fn values(key: SettingKey) -> (Vec<Value>, Vec<Value>) {
    let tags = |n: usize| json!((0..n).map(|i| format!("nhãn {i}")).collect::<Vec<_>>());
    match key {
        SettingKey::ModerationPrereview => (
            vec![json!("all"), json!("none"), json!("untrusted")],
            vec![
                json!("ALL"),
                json!(""),
                json!(1),
                Value::Null,
                json!(["all"]),
            ],
        ),
        SettingKey::CatalogBlockedTags => (
            vec![tags(500), json!(["ab"]), json!(["ộ".repeat(30)]), json!([])],
            vec![
                tags(501),
                json!(["a"]),
                json!(["ộ".repeat(31)]),
                json!(["ab", "ab"]),
                json!("ab"),
                Value::Null,
            ],
        ),
        _ => {
            let (low, high) = key.limits();
            let low = low.and_then(|v| v.as_i64()).expect("a lower limit");
            let high = high.and_then(|v| v.as_i64()).expect("an upper limit");
            (
                vec![json!(low), json!(high)],
                vec![
                    json!(low - 1),
                    json!(high + 1),
                    json!(low as f64 + 0.5),
                    json!(low.to_string()),
                    json!(true),
                    json!([low]),
                    Value::Null,
                ],
            )
        }
    }
}

/// The stored value and what readers get: both must agree.
async fn stored(desk: &Desk, key: SettingKey) -> Value {
    let row: Option<Value> =
        sqlx::query_scalar("select value from governance.settings where key = $1")
            .bind(key.as_str())
            .fetch_optional(&desk.look)
            .await
            .expect("the setting");
    let row = row.unwrap_or_else(|| key.default_value());
    let mut conn = desk.look.acquire().await.expect("a connection");
    let read: Value = setting(&mut conn, key).await.expect("the setting");
    assert_eq!(read, row, "{}: the cache", key.as_str());
    row
}

/// The entry of this key in a list of the admin area.
async fn listed(desk: &Desk, path: &str, key: &str) -> Value {
    let answer = desk.get(path).await;
    assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
    let all = answer.body.as_array().expect("a list").clone();
    let mut found = all.into_iter().filter(|item| item["key"] == key);
    let item = found.next().unwrap_or_else(|| panic!("{key} is missing"));
    assert!(found.next().is_none(), "{key} is there twice");
    item
}

#[tokio::test]
async fn audit_before_after() {
    let mut desk = Desk::new().await;
    for key in SettingKey::ALL {
        let name = key.as_str();
        let path = format!("/admin/settings/{name}");
        let (right, wrong) = values(*key);
        for value in right {
            let old = stored(&desk, *key).await;
            let rows = desk.audit().await.len();
            let body = json!({ "value": value, "reason": REASON });
            let answer = desk.send("PUT", &path, body).await;
            assert_eq!(answer.seen(), DONE, "{name}: {}", answer.body);
            assert_eq!(stored(&desk, *key).await, value, "{name}");
            let row = (
                "settings.change".to_owned(),
                "setting".to_owned(),
                name.to_owned(),
                Some(json!({ "value": old })),
                Some(json!({ "value": value })),
                Some(REASON.to_owned()),
                Some(desk.admin.as_uuid()),
            );
            assert_eq!(desk.audit().await[rows..], [row], "{name}");
            let item = listed(&desk, "/admin/settings", name).await;
            assert_eq!(item["value"], value, "{name}");
            assert_eq!(item["default"], key.default_value(), "{name}");
            let (min, max) = key.limits();
            assert_eq!(item.get("min").cloned(), min, "{name}");
            assert_eq!(item.get("max").cloned(), max, "{name}");
            assert!(item["updatedAt"].is_string(), "{name}");
        }
        let before = desk.picture().await;
        for value in wrong {
            let body = json!({ "value": value, "reason": REASON });
            let answer = desk.send("PUT", &path, body).await;
            assert_eq!(answer.seen(), BAD_VALUE, "{name}: {value}");
            assert_eq!(answer.fields(), ["value"], "{name}: {value}");
            assert_eq!(desk.picture().await, before, "{name}: {value}");
        }
    }
    let answer = desk.get("/admin/settings").await;
    let list = answer.body.as_array().expect("a list");
    let names: Vec<&str> = list
        .iter()
        .map(|item| item["key"].as_str().expect("a key"))
        .collect();
    let all: Vec<&str> = SettingKey::ALL.iter().map(SettingKey::as_str).collect();
    assert_eq!(names, all);
    flags(&desk).await;
    reasons_and_codes(&desk).await;
    a_reader_before_the_commit(&mut desk).await;
    rollback(&mut desk).await;
    wrong_in_the_database(&desk).await;
}

async fn flags(desk: &Desk) {
    for flag in Flag::ALL {
        let name = flag.as_str();
        let path = format!("/admin/flags/{name}");
        for (old, new) in [(true, false), (false, true)] {
            let rows = desk.audit().await.len();
            let body = json!({ "enabled": new, "reason": REASON });
            let answer = desk.send("PUT", &path, body).await;
            assert_eq!(answer.seen(), DONE, "{name}: {}", answer.body);
            let row = (
                "flags.change".to_owned(),
                "flag".to_owned(),
                name.to_owned(),
                Some(json!({ "enabled": old })),
                Some(json!({ "enabled": new })),
                Some(REASON.to_owned()),
                Some(desk.admin.as_uuid()),
            );
            assert_eq!(desk.audit().await[rows..], [row], "{name}");
            let mut conn = desk.look.acquire().await.expect("a connection");
            assert_eq!(enabled(&mut conn, *flag).await.expect("the flag"), new);
            let item = listed(desk, "/admin/flags", name).await;
            assert_eq!(item["enabled"], new, "{name}");
            let text = item["description"].as_str().expect("a description");
            assert!(!text.is_empty(), "{name}");
        }
    }
    let before = desk.picture().await;
    for (path, body, code) in [
        (
            "/admin/flags/nope",
            json!({ "enabled": true, "reason": REASON }),
            "flag",
        ),
        (
            "/admin/settings/nope",
            json!({ "value": 1, "reason": REASON }),
            "setting",
        ),
    ] {
        let answer = desk.send("PUT", path, body).await;
        let code = format!("governance.{code}_not_found");
        assert_eq!(answer.seen(), (404, code.as_str()));
        assert_eq!(desk.picture().await, before);
    }
}

/// 3 to 300 characters without the spaces around them, and a code that is not too old.
async fn reasons_and_codes(desk: &Desk) {
    let key = SettingKey::LimitsStoryTitleMax.as_str();
    for (path, field, values) in [
        (
            format!("/admin/settings/{key}"),
            "value",
            [json!(100), json!(101)],
        ),
        (
            "/admin/flags/uploads".to_owned(),
            "enabled",
            [json!(false), json!(true)],
        ),
    ] {
        let mut values = values.into_iter().cycle();
        for (length, right) in [(0, false), (2, false), (3, true), (300, true), (301, false)] {
            let before = desk.picture().await;
            let reason = format!(" {}  ", "ộ".repeat(length));
            let mut body = json!({ "reason": reason });
            body[field] = values.next().expect("a value");
            let answer = desk.send("PUT", &path, body).await;
            if right {
                assert_eq!(answer.seen(), DONE, "{path}: {length}");
                let rows = desk.audit().await;
                let said = rows.last().and_then(|row| row.5.clone());
                assert_eq!(said, Some("ộ".repeat(length)), "{path}");
            } else {
                assert_eq!(answer.seen(), BAD_REASON, "{path}: {length}");
                assert_eq!(answer.fields(), ["reason"], "{path}: {length}");
                assert_eq!(desk.picture().await, before, "{path}: {length}");
            }
        }
    }
    let body = json!({ "enabled": true, "reason": REASON });
    desk.pass(600);
    let answer = desk.send("PUT", "/admin/flags/uploads", body.clone()).await;
    assert_eq!(answer.seen(), DONE, "ten minutes");
    desk.pass(1);
    let before = desk.picture().await;
    let answer = desk.send("PUT", "/admin/flags/uploads", body).await;
    assert_eq!(answer.seen(), (403, "auth.mfa_required"));
    assert_eq!(desk.picture().await, before);
    assert_eq!(
        desk.get("/admin/flags").await.status,
        200,
        "reading goes on"
    );
}

/// Somebody reads the old value after it was written and before the commit. After the commit
/// everybody gets the new one, and not that old one from the cache.
async fn a_reader_before_the_commit(desk: &mut Desk) {
    desk.code_at = desk.now();
    let desk = &*desk;
    let (key, flag) = (SettingKey::LimitsSynopsisMax, Flag::Comments);
    let old = stored(desk, key).await;
    let new = json!(old.as_i64().expect("a number") - 1);
    for (path, body) in [
        (
            format!("/admin/settings/{}", key.as_str()),
            json!({ "value": new, "reason": REASON }),
        ),
        (
            format!("/admin/flags/{}", flag.as_str()),
            json!({ "enabled": false, "reason": REASON }),
        ),
    ] {
        let mut holder = desk.look.begin().await.expect("a transaction");
        sqlx::query("lock table governance.audit_log in exclusive mode")
            .execute(&mut *holder)
            .await
            .expect("the change must wait for its audit row");
        let read = async {
            desk.somebody_waits().await;
            let mut conn = desk.look.acquire().await.expect("a connection");
            let _: Value = setting(&mut conn, key).await.expect("the setting");
            enabled(&mut conn, flag).await.expect("the flag");
            holder.commit().await.expect("let the change go on");
        };
        let change = async {
            let answer = desk.send("PUT", &path, body).await;
            assert_eq!(answer.seen(), DONE, "{path}: {}", answer.body);
        };
        let both = async { tokio::join!(change, read) };
        tokio::time::timeout(LIMIT, both)
            .await
            .expect("the change ends");
    }
    assert_eq!(stored(desk, key).await, new);
    let mut conn = desk.look.acquire().await.expect("a connection");
    assert!(!enabled(&mut conn, flag).await.expect("the flag"));
    drop(conn);
    let body = json!({ "enabled": true, "reason": REASON });
    let path = format!("/admin/flags/{}", flag.as_str());
    assert_eq!(desk.send("PUT", &path, body).await.seen(), DONE);
}

/// The audit row cannot be written: no change, and the cache of this process has none either.
async fn rollback(desk: &mut Desk) {
    desk.code_at = desk.now();
    let key = SettingKey::LimitsCommentCharsMax;
    let path = format!("/admin/settings/{}", key.as_str());
    let old = stored(desk, key).await;
    desk.close_audit_log(true).await;
    let before = desk.picture().await;
    let body = json!({ "value": 1234, "reason": REASON });
    let answer = desk.send("PUT", &path, body.clone()).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    let off = json!({ "enabled": false, "reason": REASON });
    let answer = desk.send("PUT", "/admin/flags/comments", off).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    assert_eq!(desk.picture().await, before);
    assert_eq!(stored(desk, key).await, old);
    let mut conn = desk.look.acquire().await.expect("a connection");
    assert!(enabled(&mut conn, Flag::Comments).await.expect("the flag"));
    drop(conn);
    desk.close_audit_log(false).await;
    assert_eq!(desk.send("PUT", &path, body).await.seen(), DONE);
}

/// Counts the warnings of this crate in this thread.
struct Warnings(Arc<AtomicUsize>);

impl tracing::Subscriber for Warnings {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        *meta.level() == tracing::Level::WARN && meta.target().starts_with("governance")
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// A value that somebody wrote past the application: the default counts, with one warning.
async fn wrong_in_the_database(desk: &Desk) {
    let key = SettingKey::LimitsSynopsisMax;
    desk.sql(&format!(
        "update governance.settings set value = '\"many\"' where key = '{}'",
        key.as_str()
    ))
    .await;
    let warnings = Arc::new(AtomicUsize::new(0));
    let guard = tracing::subscriber::set_default(Warnings(warnings.clone()));
    let item = listed(desk, "/admin/settings", key.as_str()).await;
    drop(guard);
    assert_eq!(item["value"], key.default_value());
    assert_eq!(warnings.load(Ordering::SeqCst), 1);
    // The next change says what really stood there.
    let path = format!("/admin/settings/{}", key.as_str());
    let body = json!({ "value": 2000, "reason": REASON });
    assert_eq!(desk.send("PUT", &path, body).await.seen(), DONE);
    let rows = desk.audit().await;
    let row = rows.last().expect("a row");
    assert_eq!(row.3, Some(json!({ "value": "many" })));
    assert_eq!(row.4, Some(json!({ "value": 2000 })));
}
