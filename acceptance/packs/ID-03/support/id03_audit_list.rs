//! ID-03: looking things up in the audit log.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-03/`.
use std::collections::BTreeSet;

use kernel::UserId;
use serde_json::Value;

use crate::desk::{Answer, Desk, encoded};

const BAD: (u16, &str) = (422, "governance.bad_filter");

/// `count` rows that long before the clock, all in the same moment. Answers with their ids.
async fn add(desk: &Desk, count: i32, before: &str, actor: UserId, action: &str) -> Vec<i64> {
    sqlx::query_scalar(
        "insert into governance.audit_log
             (at, actor_id, action, target_type, target_id, reason, before, after)
         select $1 - $2::interval, $3, $4, 'user', n::text, 'một lý do',
                '{\"n\": 1}'::jsonb, '{\"n\": 2}'::jsonb
         from generate_series(1, $5) n returning id",
    )
    .bind(desk.now().as_offset())
    .bind(before)
    .bind(actor.as_uuid())
    .bind(action)
    .bind(count)
    .fetch_all(&desk.look)
    .await
    .expect("add rows")
}

fn ids(answer: &Answer) -> Vec<i64> {
    assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
    let items = answer.body["items"].as_array().expect("a list");
    assert!(items.len() <= 50, "{} in one page", items.len());
    items
        .iter()
        .map(|item| item["id"].as_i64().expect("a number"))
        .collect()
}

/// The ids of all pages of this question.
async fn all(desk: &Desk, question: &str) -> Vec<i64> {
    let mut found = Vec::new();
    let mut path = format!("/admin/audit?{question}");
    for _ in 0..40 {
        let answer = desk.get(&path).await;
        found.extend(ids(&answer));
        let Value::String(next) = &answer.body["nextCursor"] else {
            return found;
        };
        path = format!("/admin/audit?{question}&cursor={}", encoded(next));
    }
    panic!("{question}: the list has no end");
}

fn days(desk: &Desk, seconds: i64) -> String {
    let moment = desk.now().as_offset() + time::Duration::seconds(seconds);
    let moment = kernel::Timestamp::from_offset(moment);
    let text = serde_json::to_value(moment).expect("a text");
    encoded(text.as_str().expect("a text"))
}

const DAY: i64 = 86_400;

#[tokio::test]
async fn no_gap_and_no_repeat() {
    let desk = Desk::new().await;
    let actor = UserId::new();
    // Pages end in the middle of rows with the same time: only the id tells them apart.
    let mut expected = Vec::new();
    for hours in [9, 7, 5, 3] {
        let mut rows = add(&desk, 33, &format!("{hours} hours"), actor, "acc.old").await;
        rows.reverse();
        expected = [rows, expected].concat();
    }
    assert_eq!(all(&desk, "").await, expected, "the newest first");

    let mut found = Vec::new();
    let mut path = "/admin/audit".to_owned();
    for page in 0..40 {
        let answer = desk.get(&path).await;
        found.extend(ids(&answer));
        let Value::String(next) = &answer.body["nextCursor"] else {
            break;
        };
        path = format!("/admin/audit?cursor={}", encoded(next));
        // Now, at the time of rows that were shown, and among rows that come later.
        for before in ["0 hours", "3 hours", "6 hours"] {
            add(&desk, 7, before, actor, "acc.new").await;
        }
        assert!(page < 39, "the list has no end");
    }
    let different: BTreeSet<&i64> = found.iter().collect();
    assert_eq!(different.len(), found.len(), "a row came twice");
    let old: BTreeSet<&i64> = expected.iter().collect();
    found.retain(|id| old.contains(id));
    assert_eq!(found, expected, "a row is missing");

    let answer = desk.get("/admin/audit?cursor=x").await;
    assert_eq!(answer.seen(), (422, "pagination.bad_cursor"));
}

#[tokio::test]
async fn filters_and_range() {
    let desk = Desk::new().await;
    let (phuc, an) = (UserId::new(), UserId::new());
    let old = add(&desk, 1, "2208 hours", phuc, "acc.one").await;
    let too_old = add(&desk, 1, "2208 hours 1 second", phuc, "acc.one").await;
    let mid = add(&desk, 2, "24 hours", an, "acc.one").await;
    let new = add(&desk, 1, "0 hours", phuc, "acc.two").await;
    let (first, second) = (mid[0], mid[1]);

    // 2,208 hours are 92 days: without a range the list goes back that far.
    assert_eq!(all(&desk, "").await, [new[0], second, first, old[0]]);
    let by = |who: UserId| format!("actor={who}");
    assert_eq!(all(&desk, &by(phuc)).await, [new[0], old[0]]);
    assert_eq!(all(&desk, "action=acc.two").await, new);
    assert_eq!(all(&desk, "action=acc").await, [0_i64; 0], "whole names");
    assert_eq!(all(&desk, "target=user:2").await, [second]);
    assert_eq!(all(&desk, "target=user").await.len(), 4);
    assert_eq!(all(&desk, "target=story").await, [0_i64; 0]);
    let both = format!("{}&action=acc.one", by(phuc));
    assert_eq!(all(&desk, &both).await, old);

    // The start belongs to the range, the end does not.
    let (yesterday, later) = (days(&desk, -DAY), days(&desk, 1 - DAY));
    let range = format!("from={yesterday}&to={later}");
    assert_eq!(all(&desk, &range).await, [second, first]);
    let range = format!("from={later}");
    assert_eq!(all(&desk, &range).await, new);
    let range = format!("to={yesterday}");
    assert_eq!(all(&desk, &range).await, [old[0], too_old[0]]);
    let range = format!("from={}&to={}", days(&desk, -93 * DAY), days(&desk, -DAY));
    assert_eq!(all(&desk, &range).await, [old[0], too_old[0]], "92 days");

    for (question, field) in [
        (
            format!("from={}&to={}", days(&desk, -93 * DAY - 1), yesterday),
            "from",
        ),
        (format!("from={}", days(&desk, -92 * DAY - 1)), "from"),
        (format!("from={later}&to={yesterday}"), "from"),
        ("from=yesterday".to_owned(), "from"),
        ("to=2027-13-01T00:00:00Z".to_owned(), "to"),
        ("actor=phuc".to_owned(), "actor"),
    ] {
        let answer = desk.get(&format!("/admin/audit?{question}")).await;
        assert_eq!(answer.seen(), BAD, "{question}");
        assert_eq!(answer.fields(), [field], "{question}");
    }

    let answer = desk.get("/admin/audit?action=acc.two").await;
    let item = &answer.body["items"][0];
    assert_eq!(item["actor"]["id"], phuc.to_string());
    assert_eq!(item["actor"].get("handle"), Some(&Value::Null), "{item}");
    assert_eq!(item["action"], "acc.two");
    assert_eq!(item["targetType"], "user");
    assert_eq!(item["targetId"], "1");
    assert_eq!(item["reason"], "một lý do");
    assert_eq!(item["before"]["n"], 1);
    assert_eq!(item["after"]["n"], 2);
    let at = serde_json::to_value(desk.now()).expect("a time");
    assert_eq!(item["at"], at);
}
