//! Part `decisions`: what the author reads about a decision, and what nobody reads.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/NT-01/`.

use kernel::{CaseId, ChapterId, CommentId, StoryId, UserId};
use moderation::api::events::{DecisionMadeV1, DecisionTarget};
use moderation::api::{DecisionAction, ReasonCode};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    Pause, World, accounts, break_table, chapter, ended, ending, fine, in_time, reader,
    repair_table, run, story, until_blocked,
};

/// Word, and the texts for a story, a chapter and a comment. `None`: the author hears nothing.
#[rustfmt::skip]
const ACTIONS: [(DecisionAction, &str, Option<[&str; 3]>); 6] = [
    (DecisionAction::Approve, "approve",
     Some(["Truyện đã được duyệt", "Chương đã được duyệt", "Bình luận đã được duyệt"])),
    (DecisionAction::Reject, "reject",
     Some(["Truyện chưa được duyệt", "Chương chưa được duyệt", "Bình luận chưa được duyệt"])),
    (DecisionAction::Hide, "hide",
     Some(["Truyện đã bị ẩn", "Chương đã bị ẩn", "Bình luận đã bị ẩn"])),
    (DecisionAction::Restore, "restore",
     Some(["Truyện đã được hiện lại", "Chương đã được hiện lại", "Bình luận đã được hiện lại"])),
    (DecisionAction::Dismiss, "dismiss", None),
    (DecisionAction::Takedown, "takedown",
     Some(["Truyện đã bị gỡ vì bản quyền", "Chương đã bị gỡ vì bản quyền",
           "Bình luận đã bị gỡ vì bản quyền"])),
];

#[rustfmt::skip]
const REASONS: [(Option<ReasonCode>, &str, &str); 11] = [
    (Some(ReasonCode::Spam), "spam", "Quảng cáo hoặc nội dung lặp lại"),
    (Some(ReasonCode::Harassment), "harassment", "Xúc phạm hoặc quấy rối người khác"),
    (Some(ReasonCode::Hate), "hate", "Kích động thù ghét"),
    (Some(ReasonCode::Violence), "violence", "Bạo lực vượt quá giới hạn cho phép"),
    (Some(ReasonCode::Sexual), "sexual", "Nội dung tình dục không được phép"),
    (Some(ReasonCode::Minors), "minors", "Nội dung gây hại cho trẻ em"),
    (Some(ReasonCode::Copyright), "copyright", "Có dấu hiệu vi phạm bản quyền"),
    (Some(ReasonCode::NotReady), "not_ready", "Truyện chưa đủ nội dung để đăng"),
    (Some(ReasonCode::WrongInfo), "wrong_info",
     "Tên, bìa, thể loại hoặc giới thiệu chưa đúng với truyện"),
    (Some(ReasonCode::Other), "other", "Vi phạm quy định cộng đồng"),
    (None, "", ""),
];

fn made(
    target: (DecisionTarget, Uuid),
    action: DecisionAction,
    reason_code: Option<ReasonCode>,
    affected_user_id: Option<UserId>,
) -> DecisionMadeV1 {
    DecisionMadeV1 {
        case_id: CaseId::new(),
        target_type: target.0,
        target_id: target.1,
        action,
        reason_code,
        affected_user_id,
    }
}

async fn comment(w: &mut World, story: StoryId, writer: UserId) -> CommentId {
    let id = CommentId::new();
    let sql = format!(
        "insert into community.comments (id, story_id, user_id, body)
         values ('{id}', '{story}', '{writer}', 'zzBinhLuan')"
    );
    run(&mut w.conn, &sql).await;
    id
}

/// The newest line of this person, without its id and time.
async fn newest(w: &World, who: UserId) -> Value {
    let mut line = w.page(who, "?limit=1").await["items"][0].take();
    for field in ["id", "at"] {
        let gone = line.as_object_mut().and_then(|line| line.remove(field));
        assert!(gone.is_some_and(|value| value.is_string()), "{field}");
    }
    line
}

#[tokio::test]
async fn texts() {
    let mut w = World::new().await;
    let (binh, ha, mai) = (reader(1), reader(2), reader(3));
    accounts(&mut w.conn, &[binh, ha, mai]).await;
    let (chi, story) = (w.chi, w.story);
    let chapter_id = chapter(&mut w.conn, story, 3).await;
    let comment_id = comment(&mut w, story, binh).await;
    let title = "Kiếm Tôn Vô Cực 🐉 <script>";
    let on_story = format!("/truyen/s-{story}");
    let on_chapter = format!("/truyen/s-{story}/chuong-3");
    let targets = [
        (DecisionTarget::Story, story.as_uuid(), chi, json!(on_story)),
        (
            DecisionTarget::Chapter,
            chapter_id.as_uuid(),
            chi,
            json!(on_chapter),
        ),
        (
            DecisionTarget::Comment,
            comment_id.as_uuid(),
            binh,
            Value::Null,
        ),
        (DecisionTarget::User, binh.as_uuid(), binh, Value::Null),
    ];
    let names = ["story", "chapter", "comment", "user"];
    for (place, (kind, target, affected, path)) in targets.into_iter().enumerate() {
        for (action, word, lines) in ACTIONS {
            for (reason, code, reason_text) in REASONS {
                let what = format!("{word} {} {code}", names[place]);
                let before = w.rows().await;
                let event = made((kind, target), action, reason, Some(affected));
                let mut job = w.send(&event).await;
                // What a later version of the event might tell, and nobody may pass on.
                job.payload["data"]["note"] = json!("zzghichú");
                job.payload["data"]["decidedBy"] = json!(ha);
                job.payload["data"]["reporterId"] = json!(mai);
                w.done(&job).await;
                fine(in_time("the repeat", w.courier.work(&job)).await);
                let Some(line) = lines.and_then(|lines| lines.get(place).copied()) else {
                    assert_eq!(w.rows().await, before, "{what}: nothing to tell");
                    continue;
                };
                assert_eq!(w.rows().await, before + 1, "{what}: one notice");
                let blamed = matches!(word, "reject" | "hide" | "takedown") && reason.is_some();
                let seen = newest(&w, affected).await;
                let text = if blamed {
                    json!(reason_text)
                } else {
                    Value::Null
                };
                let wanted = json!({
                    "kind": "decision", "read": false, "title": title, "path": path,
                    "first": null, "last": null, "action": line, "text": text,
                });
                assert_eq!(seen, wanted, "{what}");
                let stored = crate::support::texts(
                    &mut w.conn,
                    "select payload::text from notify.notifications
                     order by created_at desc, id desc limit 1",
                )
                .await;
                let stored: Value = serde_json::from_str(&stored[0]).expect("JSON");
                let reason = if blamed { json!(code) } else { Value::Null };
                let wanted = json!({
                    "action": word, "targetType": names[place], "targetId": target,
                    "reason": reason,
                });
                assert_eq!(stored, wanted, "{what}");
            }
        }
    }
    // Nothing of staff, reporters or cases in any column either.
    let sql = format!(
        "select id::text from notify.notifications n
         where strpos(n::text, 'zzghichú') > 0 or strpos(n::text, '{ha}') > 0
             or strpos(n::text, '{mai}') > 0 or user_id in ('{ha}', '{mai}')"
    );
    assert!(w.rows().await > 100);
    let leaks = crate::support::texts(&mut w.conn, &sql).await;
    assert!(leaks.is_empty(), "internal data: {leaks:?}");
}

/// The same event once, also side by side and after reading; each decision for itself.
#[tokio::test]
async fn one_notice_for_each_decision() {
    let mut w = World::new().await;
    let target = (DecisionTarget::Story, w.story.as_uuid());
    let chi = w.chi;
    let count = "select count(*) from notify.notifications where read_at is null";

    let reason = Some(ReasonCode::Spam);
    let mut event = made(target, DecisionAction::Hide, reason, Some(chi));
    let job = w.send(&event).await;
    let pause = Pause::at(&w.t, "after insert", "notify.notifications").await;
    let twins = [w.courier.start(&job), w.courier.start(&job)];
    until_blocked(&mut w.conn, 2).await;
    pause.end().await;
    for twin in twins {
        fine(ended(twin).await);
    }
    w.finish(&job).await;
    assert_eq!(w.rows().await, 1, "one notice for one event");
    run(
        &mut w.conn,
        "update notify.notifications set read_at = now()",
    )
    .await;
    fine(in_time("the repeat", w.courier.work(&job)).await);
    assert_eq!(w.rows().await, 1, "told again after reading");

    // The same case is decided again and again: all of it is news.
    for (action, reason) in [
        (DecisionAction::Restore, None),
        (DecisionAction::Hide, Some(ReasonCode::Hate)),
        (DecisionAction::Hide, Some(ReasonCode::Minors)),
    ] {
        (event.action, event.reason_code) = (action, reason);
        w.send(&event).await;
        w.settle().await;
    }
    assert_eq!(crate::support::number(&mut w.conn, count).await, 3);
    let page = w.page(chi, "").await;
    let seen: Vec<&Value> = page["items"]
        .as_array()
        .expect("lines")
        .iter()
        .map(|line| &line["text"])
        .collect();
    let wanted = [
        json!("Nội dung gây hại cho trẻ em"),
        json!("Kích động thù ghét"),
        Value::Null,
        json!("Quảng cáo hoặc nội dung lặp lại"),
    ];
    assert_eq!(seen, wanted.iter().collect::<Vec<_>>());

    // Nobody is affected: nobody is told.
    w.send(&made(target, DecisionAction::Hide, None, None))
        .await;
    assert_eq!(w.settle().await, 1);
    assert_eq!(w.rows().await, 4);
}

/// Authors see the title of what was hidden, everybody else does not. Looked up when read.
#[tokio::test]
async fn title_for_its_author_only() {
    let mut w = World::new().await;
    let binh = reader(1);
    accounts(&mut w.conn, &[binh]).await;
    let chi = w.chi;
    let other = story(&mut w.conn, chi, "Trăng Trên Đỉnh Mây").await;
    let chapter_id = chapter(&mut w.conn, other, 8).await;
    let comment_id = comment(&mut w, other, binh).await;
    let reason = Some(ReasonCode::Other);
    for (target, affected) in [
        ((DecisionTarget::Story, other.as_uuid()), chi),
        ((DecisionTarget::Chapter, chapter_id.as_uuid()), chi),
        ((DecisionTarget::Comment, comment_id.as_uuid()), binh),
        ((DecisionTarget::Story, other.as_uuid()), binh),
        ((DecisionTarget::Chapter, chapter_id.as_uuid()), binh),
        ((DecisionTarget::Story, Uuid::now_v7()), chi),
        ((DecisionTarget::Chapter, ChapterId::new().as_uuid()), chi),
        ((DecisionTarget::Comment, CommentId::new().as_uuid()), chi),
    ] {
        w.send(&made(target, DecisionAction::Hide, reason, Some(affected)))
            .await;
        w.settle().await;
    }
    // Title and path of all lines of both, the oldest first.
    let mut seen = Vec::new();
    let all = format!("update catalog.stories set title = 'Tên mới' where id = '{other}'");
    for change in [
        all.as_str(),
        "update catalog.chapters set state = 'hidden'",
        "update catalog.stories set review_state = 'hidden'",
    ] {
        run(&mut w.conn, change).await;
        for person in [chi, binh] {
            let page = w.page(person, "").await;
            let lines = page["items"].as_array().expect("lines");
            let lines: Vec<Value> = lines
                .iter()
                .rev()
                .map(|line| json!([line["title"], line["path"]]))
                .collect();
            seen.push(json!(lines));
            assert!(!page.to_string().contains("zzBinhLuan"), "a comment leaks");
            assert!(!page.to_string().contains("zzTenChuong"), "a chapter leaks");
        }
    }
    let (title, on_story) = ("Tên mới", format!("/truyen/s-{other}"));
    let on_chapter = format!("{on_story}/chuong-8");
    let none = json!([null, null]);
    let wanted = [
        json!([[title, on_story], [title, on_chapter], none, none, none]),
        json!([[title, null], [title, on_story], [title, on_chapter]]),
        json!([[title, on_story], [title, null], none, none, none]),
        json!([[title, null], [title, on_story], [title, null]]),
        json!([[title, null], [title, null], none, none, none]),
        json!([none, none, none]),
    ];
    assert_eq!(seen, wanted);
}

#[tokio::test]
async fn failures_of_decisions() {
    let mut w = World::new().await;
    let target = (DecisionTarget::Story, w.story.as_uuid());
    let chi = w.chi;
    let event = made(target, DecisionAction::Approve, None, Some(chi));
    let job = w.send(&event).await;
    for (field, value) in [
        ("action", json!("praise")),
        ("targetType", json!("site")),
        ("targetId", json!("x")),
        ("caseId", Value::Null),
        ("reasonCode", json!("because")),
        ("affectedUserId", json!(7)),
    ] {
        let mut payload = job.payload.clone();
        payload["data"][field] = value;
        let result = w.courier.run(&job.kind, job.id, payload.clone()).await;
        assert_eq!(ending(&result), "permanent", "{payload}");
    }
    let mut payload = job.payload.clone();
    payload["eventId"] = json!("x");
    let result = w.courier.run(&job.kind, job.id, payload).await;
    assert_eq!(ending(&result), "permanent");

    break_table(&mut w.conn, "notify.notifications").await;
    let result = in_time("a broken run", w.courier.work(&job)).await;
    assert_eq!(ending(&result), "retry");
    repair_table(&mut w.conn, "notify.notifications").await;
    assert_eq!(w.rows().await, 0);
    w.done(&job).await;
    assert_eq!(w.told().await, [chi], "the failure left no trace");
}
