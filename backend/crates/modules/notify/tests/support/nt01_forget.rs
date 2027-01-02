//! A deleted user: nothing stays and nothing comes back, whoever is faster.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/NT-01/`.

use identity::api::events::UserDeletedV1;
use kernel::{CaseId, UserId};
use moderation::api::DecisionAction;
use moderation::api::events::{DecisionMadeV1, DecisionTarget};

use crate::support::{
    Pause, World, accounts, ended, fine, follow_story, in_time, reader, run, until_blocked,
    until_blocked_or_done,
};

/// What ID-02 does in the transaction that sends the event.
async fn close_account(w: &mut World, user: UserId) {
    let sql = format!(
        "update identity.users set status = 'deleted', deleted_at = now() where id = '{user}'"
    );
    run(&mut w.conn, &sql).await;
}

fn restored(w: &World, user: UserId) -> DecisionMadeV1 {
    DecisionMadeV1 {
        case_id: CaseId::new(),
        target_type: DecisionTarget::Story,
        target_id: w.story.as_uuid(),
        action: DecisionAction::Restore,
        reason_code: None,
        affected_user_id: Some(user),
    }
}

/// Events and steps that come after the deletion, and the deletion twice.
#[tokio::test]
async fn nothing_comes_back() {
    let mut w = World::new().await;
    let (binh, mai) = (reader(1), reader(2));
    accounts(&mut w.conn, &[binh, mai]).await;
    follow_story(&mut w.conn, w.story, &[binh, mai]).await;
    w.tell_all(1).await;
    run(
        &mut w.conn,
        "update notify.notifications set read_at = now()",
    )
    .await;
    w.tell_all(2).await;
    for user in [binh, mai] {
        let decision = restored(&w, user);
        w.send(&decision).await;
        w.settle().await;
        assert_eq!(w.spans(user).await, ["1 1 read", "2 2 new", "new"]);
    }

    // The jobs of `community` are late: the deleted one still stands in the lists.
    let (_, sent) = w.publish(3).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("a step");
    close_account(&mut w, binh).await;
    let deleted = w.send(&UserDeletedV1 { user_id: binh }).await;
    w.done(&deleted).await;
    assert!(w.spans(binh).await.is_empty(), "something is left");
    w.done(&step).await;
    let decision = restored(&w, binh);
    w.send(&decision).await;
    w.settle().await;
    w.tell_all(4).await;
    assert!(w.spans(binh).await.is_empty(), "something came back");

    fine(in_time("the repeat", w.courier.work(&deleted)).await);
    assert!(w.spans(binh).await.is_empty());
    assert_eq!(w.spans(mai).await, ["1 1 read", "2 4 new", "new"]);
}

/// The step or the decision has written the row, but has not committed it.
#[tokio::test]
async fn deletion_waits_for_an_open_step() {
    let mut w = World::new().await;
    let people = [reader(1), reader(2), reader(3)];
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;
    let (_, sent) = w.publish(1).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("a step");
    w.finish(&step).await;
    let decision = restored(&w, people[2]);
    let decided = w.send(&decision).await;
    w.finish(&decided).await;
    for (job, user) in [(step, people[0]), (decided, people[2])] {
        let deleted = w.send(&UserDeletedV1 { user_id: user }).await;
        let pause = Pause::at(&w.t, "after insert", "notify.notifications").await;
        let telling = w.courier.start(&job);
        until_blocked(&mut w.conn, 1).await;
        close_account(&mut w, user).await;
        let deleting = w.courier.start(&deleted);
        until_blocked_or_done(&mut w.conn, 2, &deleting).await;
        pause.end().await;
        fine(ended(telling).await);
        fine(ended(deleting).await);
        w.finish(&deleted).await;
        assert!(w.spans(user).await.is_empty(), "{}: a row left", job.kind);
    }
    assert_eq!(w.told().await, [people[1]], "the others keep theirs");
}

/// The deletion is at work; a step that waits for it must look at the accounts afterwards.
#[tokio::test]
async fn step_waits_for_an_open_deletion() {
    let mut w = World::new().await;
    let people = [reader(1), reader(2), reader(3)];
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;
    let (_, sent) = w.publish(1).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("a step");
    w.finish(&step).await;
    let decision = restored(&w, people[2]);
    let decided = w.send(&decision).await;
    w.finish(&decided).await;
    for (job, user) in [(step, people[0]), (decided, people[2])] {
        let deleted = w.send(&UserDeletedV1 { user_id: user }).await;
        let pause = Pause::at(&w.t, "before delete", "notify.notifications").await;
        let deleting = w.courier.start(&deleted);
        until_blocked(&mut w.conn, 1).await;
        let telling = w.courier.start(&job);
        until_blocked_or_done(&mut w.conn, 2, &telling).await;
        close_account(&mut w, user).await;
        pause.end().await;
        fine(ended(deleting).await);
        fine(ended(telling).await);
        w.finish(&deleted).await;
        assert!(w.spans(user).await.is_empty(), "{}: a new row", job.kind);
    }
    assert_eq!(w.told().await, [people[1]], "the others are told");
}
