//! Hiding, restoring and deleting by people who keep order.
//!
//! PROTECTED: a module branch must not change this file.

use community::api::{
    CommentState, HiddenBy, comment_for_case, comment_refs, hide_comment, restore_comment,
};
use kernel::{Capability, CommentId};
use serde_json::{Value, json};

use crate::support::{MINUTE, Person, World};

const SHOWN: &str = "visible -";
const BY_AUTHOR: &str = "hidden author";
const BY_STAFF: &str = "hidden staff";
const DELETED: &str = "deleted -";

const DONE: (u16, &str) = (204, "");
const NO: (u16, &str) = (403, "auth.forbidden");
const CODE: (u16, &str) = (403, "auth.mfa_required");
const GUEST: (u16, &str) = (401, "auth.required");
const GONE: (u16, &str) = (404, "comment.not_found");

/// The rows of the audit: who did what to which comment, and why.
async fn audit(world: &World) -> Vec<Value> {
    sqlx::query_scalar(
        "select jsonb_build_object('actor', actor_id, 'action', action, 'type', target_type,
                    'target', target_id, 'reason', reason, 'before', before, 'after', after)
         from governance.audit_log order by id",
    )
    .fetch_all(&mut *world.conn().await)
    .await
    .unwrap()
}

/// Brings a comment into this state.
async fn into_state(world: &World, state: &str, chi: &Person, an: &Person, id: CommentId) {
    let by = match state {
        BY_AUTHOR => Some((chi, "hide")),
        BY_STAFF => Some((an, "hide")),
        DELETED => Some((an, "delete")),
        _ => None,
    };
    if let Some((who, action)) = by {
        world.act(Some(who), action, id).await.must_be(204, "");
    }
    assert_eq!(world.state(id).await, state);
}

/// One action, twice. The second time nothing happens.
async fn twice(
    world: &World,
    who: Option<&Person>,
    action: &str,
    id: CommentId,
    wanted: (u16, &str),
    (before, after): (&str, &str),
    staff: bool,
) {
    let name = who.map_or("guest", |who| who.handle.as_str());
    let name = format!("{name}: {action} of {before}");
    let (rows, events) = (audit(world).await.len(), world.events().await.len());
    let all = world.everything().await;
    let answer = world.act(who, action, id).await;
    let seen = (answer.status, answer.code.as_str());
    assert_eq!(seen, wanted, "{name}: {}", answer.text);
    assert_eq!(world.state(id).await, after, "{name}");
    if before == after {
        assert_eq!(world.everything().await, all, "{name}: nothing changes");
    }
    let changed = before != after;
    let written = audit(world).await.len() - rows;
    assert_eq!(written, usize::from(changed && staff), "{name}: audit rows");
    let shown = [before, after].map(|state| state == SHOWN);
    let told = world.events().await.len() - events;
    assert_eq!(told, usize::from(shown[0] != shown[1]), "{name}: events");

    let all = world.everything().await;
    let answer = world.act(who, action, id).await;
    let seen = (answer.status, answer.code.as_str());
    assert_eq!(seen, wanted, "{name}, again: {}", answer.text);
    assert_eq!(world.everything().await, all, "{name}, again");
}

/// Who may do what with the comment of a reader, in every state.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permission_table() {
    let world = World::new().await;
    let (chi, dung) = (world.author("chi").await, world.author("dung").await);
    let (ha, an) = (world.staff("ha").await, world.admin("an").await);
    let vy = world.staff("vy").await.without_mfa();
    let mai = world.reader("mai").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let states = [SHOWN, BY_AUTHOR, BY_STAFF, DELETED];
    // For each action: the answer and the state after it, in the order of `states`.
    type Cell = ((u16, &'static str), &'static str);
    let all = |answer: (u16, &'static str)| states.map(|state| (answer, state));
    let no_comment = |answer: (u16, &'static str)| {
        let mut cells = all(answer);
        cells[3] = (GONE, DELETED);
        cells
    };
    let deletes = [(DONE, DELETED); 4];
    let hides = |to: [&'static str; 3]| -> [Cell; 4] {
        [(DONE, to[0]), (DONE, to[1]), (DONE, to[2]), (GONE, DELETED)]
    };
    let binh = world.reader("binh").await;
    let table: [(Option<&Person>, [[Cell; 4]; 3]); 8] = [
        (None, [all(GUEST), all(GUEST), all(GUEST)]),
        // The writer may take it back, and nothing else.
        (Some(&binh), [no_comment(NO), no_comment(NO), deletes]),
        (Some(&mai), [no_comment(NO), no_comment(NO), all(NO)]),
        // The author of the story. What staff has hidden stays hidden.
        (
            Some(&chi),
            [
                hides([BY_AUTHOR, BY_AUTHOR, BY_STAFF]),
                [
                    (DONE, SHOWN),
                    (DONE, SHOWN),
                    (NO, BY_STAFF),
                    (GONE, DELETED),
                ],
                all(NO),
            ],
        ),
        (Some(&dung), [no_comment(NO), no_comment(NO), all(NO)]),
        // Staff takes over what an author has hidden.
        (
            Some(&ha),
            [hides([BY_STAFF; 3]), hides([SHOWN; 3]), deletes],
        ),
        (
            Some(&an),
            [hides([BY_STAFF; 3]), hides([SHOWN; 3]), deletes],
        ),
        (Some(&vy), [no_comment(CODE), no_comment(CODE), all(CODE)]),
    ];
    for (who, rows) in table {
        let staff = who.is_some_and(|who| who.id == ha.id || who.id == an.id);
        for (action, cells) in ["hide", "restore", "delete"].iter().zip(rows) {
            for (before, (wanted, after)) in states.iter().zip(cells) {
                let text = format!("{:?} {action} {before}", who.map(|who| &who.handle));
                let id = world.write(&binh, here, None, &text).await;
                into_state(&world, before, &chi, &an, id).await;
                twice(&world, who, action, id, wanted, (before, after), staff).await;
            }
        }
        // Sixty an hour is another test.
        world.later(10 * MINUTE);
        world.counters_are_right("the table").await;
    }
    let others = format!(
        "select count(*) from governance.audit_log where actor_id not in ('{}', '{}')",
        ha.id, an.id
    );
    assert_eq!(
        world.number(&others).await,
        0,
        "only staff stands in the audit"
    );
}

/// The comments of those who keep order. Nobody brings back an own comment that somebody else
/// has hidden (#308).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn own_comments_of_who_keeps_order() {
    let world = World::new().await;
    let (chi, an) = (world.author("chi").await, world.admin("an").await);
    let ha = world.staff("ha").await;
    let (vy, no_right) = (
        world.staff("vy").await.without_mfa(),
        chi.clone().without(Capability::CommentHideOwnStory),
    );
    let of_chi = world.story(&chi, "kiem", "approved", &["published"]).await;
    let of_an = world.story(&an, "cua-an", "approved", &["published"]).await;
    let (here, there) = (of_chi.chapter(1), of_an.chapter(1));
    let binh = world.reader("binh").await;
    // Writer, place, who hid it, who acts, the action, the answer, the state after it, and
    // whether it is an act of staff.
    let cases = [
        // Chi has hidden it, under a story of Chi.
        (&chi, here, BY_AUTHOR, &chi, "restore", DONE, SHOWN, false),
        (&chi, here, BY_STAFF, &chi, "restore", NO, BY_STAFF, false),
        (&ha, here, BY_AUTHOR, &ha, "restore", NO, BY_AUTHOR, false),
        (&ha, here, BY_STAFF, &ha, "restore", NO, BY_STAFF, false),
        (&ha, here, BY_STAFF, &an, "restore", DONE, SHOWN, true),
        (&ha, here, SHOWN, &ha, "delete", DONE, DELETED, false),
        (&vy, here, SHOWN, &vy, "delete", DONE, DELETED, false),
        // An admin under their own story is its author first, and staff only for the rest.
        (&binh, there, SHOWN, &an, "hide", DONE, BY_AUTHOR, false),
        (&binh, there, BY_AUTHOR, &an, "restore", DONE, SHOWN, false),
        (&binh, there, BY_STAFF, &an, "restore", DONE, SHOWN, true),
        (&binh, there, SHOWN, &an, "delete", DONE, DELETED, true),
        (&an, there, BY_STAFF, &an, "restore", NO, BY_STAFF, false),
        (&an, there, BY_AUTHOR, &an, "restore", DONE, SHOWN, false),
        // The story is not enough, the capability counts too.
        (&binh, here, SHOWN, &no_right, "hide", NO, SHOWN, false),
    ];
    for (number, case) in cases.into_iter().enumerate() {
        let (writer, place, before, who, action, wanted, after, staff) = case;
        let id = world
            .write(writer, place, None, &format!("số {number}"))
            .await;
        let author = if place == here { &chi } else { &an };
        let colleague = if writer.id == ha.id { &an } else { &ha };
        into_state(&world, before, author, colleague, id).await;
        twice(
            &world,
            Some(who),
            action,
            id,
            wanted,
            (before, after),
            staff,
        )
        .await;
        world.later(MINUTE);
    }

    // Without the second factor an author keeps order under the own story, and only there.
    let plain = an.clone().without_mfa();
    let id = world.write(&binh, there, None, "không mã").await;
    world.act(Some(&plain), "hide", id).await.must_be(204, "");
    world
        .act(Some(&plain), "restore", id)
        .await
        .must_be(204, "");
    world.act(Some(&ha), "hide", id).await.must_be(204, "");
    world
        .act(Some(&plain), "restore", id)
        .await
        .must_be(403, "auth.mfa_required");
    world
        .act(Some(&plain), "delete", id)
        .await
        .must_be(403, "auth.mfa_required");
    world.counters_are_right("own comments").await;
    let of_chi = format!(
        "select count(*) from governance.audit_log where actor_id = '{}'",
        chi.id
    );
    assert_eq!(world.number(&of_chi).await, 0, "an author leaves no row");
}

/// Staff says why. The row says what was done, and never repeats the text.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reasons_and_audit() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let binh = world.reader("binh").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.chapter(1);
    let id = world.write(&binh, here, None, "zzkhuất lời xấu").await;
    let (hide, restore) = (
        format!("/comments/{id}/hide"),
        format!("/comments/{id}/restore"),
    );
    let bad = (422, "comment.bad_reason");
    for (body, word) in [
        (json!({}), "required"),
        (json!({"reason": null}), "required"),
        // For decisions on a story only.
        (json!({"reason": "not_ready"}), "not_allowed"),
        (json!({"reason": "wrong_info"}), "not_allowed"),
    ] {
        let path = ("POST", hide.as_str());
        let answer = world.refused(Some(&ha), path, Some(&body), bad).await;
        assert_eq!(answer.fields, json!({"reason": word}), "{body}");
    }
    // The right comes before the reason.
    let path = ("POST", hide.as_str());
    world.refused(Some(&binh), path, Some(&json!({})), NO).await;

    let mut wanted = Vec::new();
    let states = [
        json!({"state": "visible", "hiddenBy": null}),
        json!({"state": "hidden", "hiddenBy": "staff"}),
        json!({"state": "deleted", "hiddenBy": null}),
    ];
    let reasons = [
        "spam",
        "harassment",
        "hate",
        "violence",
        "sexual",
        "minors",
        "copyright",
        "other",
    ];
    let row = |action: &str, reason: Value, from: usize, to: usize| {
        json!({
            "actor": ha.id, "action": format!("comment.{action}"), "type": "comment",
            "target": id.to_string(), "reason": reason, "before": states[from],
            "after": states[to],
        })
    };
    for reason in reasons {
        let body = json!({"reason": reason});
        world
            .ask(Some(&ha), "POST", &hide, Some(&body))
            .await
            .must_be(204, "");
        // Bringing something back needs no reason, but may have one.
        let (body, why) = match reason {
            "spam" => (json!({}), json!(null)),
            _ => (json!({"reason": reason}), json!(reason)),
        };
        world
            .ask(Some(&ha), "POST", &restore, Some(&body))
            .await
            .must_be(204, "");
        wanted.push(row("hide", json!(reason), 0, 1));
        wanted.push(row("restore", why, 1, 0));
    }
    world.act(Some(&ha), "delete", id).await.must_be(204, "");
    wanted.push(row("delete", json!(null), 0, 2));
    assert_eq!(audit(&world).await, wanted);

    // An author needs no reason and leaves no row.
    let second = world.write(&binh, here, None, "lời khác").await;
    for action in ["hide", "restore"] {
        let path = format!("/comments/{second}/{action}");
        world
            .ask(Some(&chi), "POST", &path, Some(&json!({})))
            .await
            .must_be(204, "");
    }
    assert_eq!(audit(&world).await.len(), wanted.len());
    let told = "select count(*) from governance.audit_log a where a::text like '%zzkhu%'";
    assert_eq!(world.number(told).await, 0);
}

/// What MO-01 calls in the transaction of its decision.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn facades_for_moderation() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (an, binh) = (world.admin("an").await, world.reader("binh").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let id = world.write(&binh, here, None, "zzkhuất lời xấu").await;
    let registry = world.registry.clone();
    let (of_ha, of_an) = (world.ctx(&ha), world.ctx(&an));
    let mut conn = world.conn().await;

    // Rolled back with the decision.
    let before = world.everything().await;
    let mut tx = world.open().await;
    hide_comment(&mut tx, &registry, &of_ha, id).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(world.everything().await, before);

    // Over what the author has hidden: no event, but from now on it is a matter of staff.
    world.act(Some(&chi), "hide", id).await.must_be(204, "");
    let events = world.events().await.len();
    for _ in 0..2 {
        hide_comment(&mut conn, &registry, &of_ha, id)
            .await
            .unwrap();
        assert_eq!(world.state(id).await, BY_STAFF);
    }
    assert_eq!(world.events().await.len(), events);
    world
        .act(Some(&chi), "restore", id)
        .await
        .must_be(403, "auth.forbidden");

    // The moderator still reads it, nobody else does.
    let case = comment_for_case(&mut conn, id).await.unwrap().unwrap();
    assert_eq!(case.state, CommentState::Hidden);
    assert_eq!(case.hidden_by, Some(HiddenBy::Staff));
    assert_eq!(case.body.as_deref(), Some("zzkhuất lời xấu"));
    assert_eq!(case.author, Some(binh.id));
    let refs = comment_refs(&mut conn, &[id]).await.unwrap();
    assert_eq!((refs[0].author, refs[0].body.clone()), (None, None));

    for _ in 0..2 {
        restore_comment(&mut conn, &registry, &of_ha, id)
            .await
            .unwrap();
        assert_eq!(world.state(id).await, SHOWN);
    }
    assert_eq!(world.events().await.len(), events + 1);
    world.counters_are_right("the facades").await;
    // The row for the audit is the decision, and that belongs to the caller.
    assert!(audit(&world).await.is_empty());

    // Who may not, may not here either.
    let own = world.write(&ha, here, None, "của Hà").await;
    hide_comment(&mut conn, &registry, &of_an, own)
        .await
        .unwrap();
    let before = world.everything().await;
    let missing = CommentId::new();
    for (who, id, hide, wanted) in [
        (&of_ha, own, false, NO),
        (&world.ctx(&chi), id, true, NO),
        (&world.ctx(&chi), id, false, NO),
        (&of_ha, missing, true, GONE),
        (&of_ha, missing, false, GONE),
    ] {
        let done = if hide {
            hide_comment(&mut conn, &registry, who, id).await
        } else {
            restore_comment(&mut conn, &registry, who, id).await
        };
        let error = done.expect_err("must be refused");
        assert_eq!((error.status, error.code), wanted);
    }
    assert_eq!(world.everything().await, before);
    restore_comment(&mut conn, &registry, &of_an, own)
        .await
        .unwrap();

    world.act(Some(&binh), "delete", id).await.must_be(204, "");
    for hide in [true, false] {
        let done = if hide {
            hide_comment(&mut conn, &registry, &of_ha, id).await
        } else {
            restore_comment(&mut conn, &registry, &of_ha, id).await
        };
        assert_eq!(done.expect_err("it is deleted").code, GONE.1);
    }
    let case = comment_for_case(&mut conn, id).await.unwrap().unwrap();
    assert_eq!((case.state, case.body), (CommentState::Deleted, None));
}
