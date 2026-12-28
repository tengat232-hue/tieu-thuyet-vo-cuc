//! ID-03: the banner on all pages.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use kernel::{CacheTag, Timestamp};
use platform::ports::Call;
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::desk::{Desk, REFRESH, at};

const START: &str = "2027-01-15T12:00:00Z";
const END: &str = "2027-01-15T13:00:00Z";
const BAD: (u16, &str) = (422, "governance.bad_announcement");
const DONE: (u16, &str) = (204, "");
const PATH: &str = "/admin/announcement";

fn banner(text: &str) -> Value {
    json!({ "text": text, "link": "/truyen/x", "startsAt": START, "endsAt": END })
}

/// `None`: 204 without a body.
async fn shown(desk: &Desk) -> Option<Value> {
    let answer = desk.get("/announcement").await;
    let cache = answer.headers["cache-control"].to_str().expect("text");
    assert_eq!(cache, "public, s-maxage=60, stale-while-revalidate=300");
    if answer.status == 204 {
        assert_eq!(answer.body, Value::Null);
        return None;
    }
    assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
    Some(answer.body)
}

async fn number(desk: &Desk) -> i64 {
    sqlx::query_scalar("select count(*) from governance.announcements")
        .fetch_one(&desk.look)
        .await
        .expect("count")
}

/// Key and time of the jobs that wait, and what they say.
async fn waiting(desk: &Desk) -> Vec<(String, OffsetDateTime, Value)> {
    sqlx::query_as(
        "select dedupe_key, run_at, payload from platform.jobs
         where kind = $1 and finished_at is null order by dedupe_key collate \"C\"",
    )
    .bind(REFRESH)
    .fetch_all(&desk.look)
    .await
    .expect("the jobs")
}

async fn only_id(desk: &Desk) -> i64 {
    sqlx::query_scalar("select id from governance.announcements")
        .fetch_one(&desk.look)
        .await
        .expect("one banner")
}

fn merged_key() -> String {
    format!("merged:{}:{REFRESH}announcement", REFRESH.len())
}

#[tokio::test]
async fn window_boundaries() {
    let desk = Desk::new().await;
    assert_eq!(shown(&desk).await, None);
    let answer = desk
        .send("PUT", PATH, banner("Bảo trì <b>12 giờ</b> 🛠"))
        .await;
    assert_eq!(answer.seen(), DONE, "{}", answer.body);

    // The change now, the start and the end in their own second and under their own keys.
    let id = only_id(&desk).await;
    let mut expected = [
        (merged_key(), desk.now()),
        (format!("announcement:{id}:start"), at(START)),
        (format!("announcement:{id}:end"), at(END)),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    let jobs = waiting(&desk).await;
    let seen: Vec<(String, Timestamp)> = jobs
        .iter()
        .map(|(key, run_at, _)| (key.clone(), Timestamp::from_offset(*run_at)))
        .collect();
    assert_eq!(seen, expected);

    let there = json!({ "text": "Bảo trì <b>12 giờ</b> 🛠", "link": "/truyen/x", "endsAt": END });
    #[rustfmt::skip]
    let moments = [
        (7_199, false), // 11:59:59
        (1,     true),  // 12:00:00
        (3_599, true),  // 12:59:59
        (1,     false), // 13:00:00
    ];
    for (seconds, visible) in moments {
        desk.pass(seconds);
        let expected = visible.then(|| there.clone());
        assert_eq!(shown(&desk).await, expected, "{:?}", desk.now());
    }

    // Each of the jobs asks for the one tag, also when the banner has been replaced.
    let payloads: Vec<Value> = jobs.into_iter().map(|job| job.2).collect();
    desk.sql("delete from governance.announcements").await;
    let refreshed = desk.work(payloads).await;
    let one = Call::Revalidate(vec![CacheTag::Announcement]);
    assert_eq!(refreshed, [one.clone(), one.clone(), one]);
}

#[tokio::test]
async fn a_new_one_replaces_the_old_one() {
    let mut desk = Desk::new().await;
    let mut later = banner("Hai");
    later["startsAt"] = "2027-01-15T10:00:00Z".into();
    let mut plain = banner("Ba");
    plain.as_object_mut().expect("an object").remove("link");
    let mut before = Value::Null;
    for (n, body) in [banner("Một"), later, plain].into_iter().enumerate() {
        let answer = desk.send("PUT", PATH, body.clone()).await;
        assert_eq!(answer.seen(), DONE, "{}", answer.body);
        assert_eq!(number(&desk).await, 1);
        let rows = desk.audit().await;
        assert_eq!(rows.len(), n + 1);
        let (action, target, id, old, new, reason, who) = rows[n].clone();
        assert_eq!(action, "announcement.change");
        assert_eq!(target, "announcement");
        assert_eq!(id, only_id(&desk).await.to_string());
        assert_eq!((reason, who), (None, Some(desk.admin.as_uuid())));
        assert_eq!(old.unwrap_or_default(), before, "the old one");
        let new = new.expect("the new one");
        for field in ["text", "startsAt", "endsAt", "link"] {
            let sent = body.get(field).unwrap_or(&Value::Null);
            assert_eq!(new.get(field).unwrap_or(&Value::Null), sent, "{field}");
        }
        before = new;
        let keys: Vec<String> = waiting(&desk).await.into_iter().map(|job| job.0).collect();
        let merged = keys.iter().filter(|key| **key == merged_key()).count();
        assert_eq!(merged, 1, "{keys:?}");
        for end in ["start", "end"] {
            let key = format!("announcement:{id}:{end}");
            assert!(keys.contains(&key), "{key}: {keys:?}");
        }
    }
    desk.pass(7_200);
    let there = shown(&desk).await.expect("a banner");
    assert_eq!(
        (&there["text"], &there["link"]),
        (&json!("Ba"), &Value::Null)
    );

    desk.sql("delete from platform.jobs").await;
    desk.code_at = desk.now();
    let answer = desk.send("DELETE", PATH, Value::Null).await;
    assert_eq!(answer.seen(), DONE, "{}", answer.body);
    assert_eq!((shown(&desk).await, number(&desk).await), (None, 0));
    let rows = desk.audit().await;
    let (action, _, _, old, new, ..) = rows.last().expect("a row").clone();
    assert_eq!(action, "announcement.remove");
    assert_eq!((old, new), (Some(before), None));
    let jobs = waiting(&desk).await;
    assert_eq!(jobs.len(), 1, "one refresh, now");
    assert_eq!(
        (&jobs[0].0, jobs[0].1),
        (&merged_key(), desk.now().as_offset())
    );
    let picture = desk.picture().await;
    let answer = desk.send("DELETE", PATH, Value::Null).await;
    assert_eq!(answer.seen(), DONE, "nothing to remove");
    assert_eq!(desk.picture().await, picture);

    // Two at the same moment, fifty times: one banner, and one row for each change.
    for round in 0..50 {
        let [one, two] = ["Một", "Hai"].map(|text| desk.request("PUT", PATH, &banner(text)));
        let answers = desk.both(one, two).await;
        for answer in &answers {
            assert_eq!(answer.seen(), DONE, "round {round}: {}", answer.body);
        }
        assert_eq!(number(&desk).await, 1, "round {round}");
        assert_eq!(desk.audit().await.len(), 4 + 3 * round + 2);
        let answer = desk.send("DELETE", PATH, Value::Null).await;
        assert_eq!(answer.seen(), DONE);
    }
    rollback(&desk).await;
}

/// The audit row cannot be written: the old banner stays, and no job is made.
async fn rollback(desk: &Desk) {
    let answer = desk.send("PUT", PATH, banner("Cũ")).await;
    assert_eq!(answer.seen(), DONE);
    desk.close_audit_log(true).await;
    let before = desk.picture().await;
    let answer = desk.send("PUT", PATH, banner("Mới")).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    let answer = desk.send("DELETE", PATH, Value::Null).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    assert_eq!(desk.picture().await, before);
}

#[tokio::test]
async fn what_a_banner_may_hold() {
    let desk = Desk::new().await;
    let long = "ộ".repeat(200);
    let decomposed = "o\u{323}\u{302}".repeat(200);
    let long_path = format!("/{}", "a".repeat(499));
    for (field, value) in [
        ("text", "a"),
        ("text", long.as_str()),
        ("text", decomposed.as_str()),
        ("text", "<script>alert(1)</script>"),
        ("link", "/"),
        ("link", "/truyen/x?a=1#b"),
        ("link", long_path.as_str()),
        ("startsAt", "2027-01-01T00:00:00Z"),
        ("startsAt", "2027-01-15T12:59:59Z"),
        ("endsAt", "2027-01-15T12:00:01Z"),
    ] {
        let mut body = banner("Bảo trì");
        body[field] = value.into();
        let answer = desk.send("PUT", PATH, body).await;
        assert_eq!(answer.seen(), DONE, "{field}: {value}");
        let stored: String = sqlx::query_scalar("select text from governance.announcements")
            .fetch_one(&desk.look)
            .await
            .expect("the text");
        if value == decomposed {
            assert_eq!(stored, long, "NFC");
        }
    }

    let too_long = "ộ".repeat(201);
    let path_too_long = format!("/{}", "a".repeat(500));
    let before = desk.picture().await;
    #[rustfmt::skip]
    let refused = [
        ("text", ""),
        ("text", "   "),
        ("text", too_long.as_str()),
        ("text", "hai\ndòng"),
        ("text", "đảo \u{202e}chữ"),
        ("link", "//evil.example"),
        ("link", "/\\evil.example"),
        ("link", "/\t/evil.example"),
        ("link", "/\n/evil.example"),
        ("link", "/truyen/\u{0}"),
        ("link", "/truyen\\..\\x"),
        ("link", " /truyen/x"),
        ("link", "/truyen/ x"),
        ("link", "https:evil"),
        ("link", "https://evil.example/truyen/x"),
        ("link", "HTTPS://evil.example"),
        ("link", "javascript:alert(1)"),
        ("link", "truyen/x"),
        ("link", "\\\\evil.example"),
        ("link", ""),
        ("link", path_too_long.as_str()),
        ("endsAt", START),
        ("endsAt", "2027-01-15T11:59:59Z"),
    ];
    for (field, value) in refused {
        let mut body = banner("Bảo trì");
        body[field] = value.into();
        let answer = desk.send("PUT", PATH, body).await;
        assert_eq!(answer.seen(), BAD, "{field}: {value:?}");
        assert_eq!(answer.fields(), [field], "{value:?}");
        assert_eq!(desk.picture().await, before, "{field}: {value:?}");
    }
    // A banner that is over before anybody sees it: at its end it is over, too.
    for end in ["2027-01-15T09:59:59Z", "2027-01-15T10:00:00Z"] {
        let mut body = banner("Bảo trì");
        body["startsAt"] = "2027-01-15T09:00:00Z".into();
        body["endsAt"] = end.into();
        let answer = desk.send("PUT", PATH, body).await;
        assert_eq!(answer.seen(), BAD, "{end}");
        assert_eq!(answer.fields(), ["endsAt"], "{end}");
    }
    assert_eq!(desk.picture().await, before);
}
