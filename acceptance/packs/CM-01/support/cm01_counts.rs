//! Counters under parallel change. Each race is made certain with a held lock: everybody
//! stands at the same row before the first one may go on.
//!
//! PROTECTED: a module branch must not change this file.

use community::api::{hide_comment, restore_comment};
use kernel::CommentId;
use serde_json::json;
use sqlx::{Postgres, Transaction};

use crate::support::{MINUTE, Person, Place, Random, Story, World, end};

/// What somebody does to a comment in a transaction that stays open.
async fn staff_does(
    world: &World,
    action: &str,
    staff: &Person,
    id: CommentId,
) -> Transaction<'static, Postgres> {
    let (mut tx, ctx) = (world.open().await, world.ctx(staff));
    let done = match action {
        "hide" => hide_comment(&mut tx, &world.registry, &ctx, id).await,
        _ => restore_comment(&mut tx, &world.registry, &ctx, id).await,
    };
    done.unwrap_or_else(|e| panic!("{action}: {e:?}"));
    tx
}

/// Somebody leaves while the same numbers change in a transaction that has not ended. A full
/// count that is written back loses the other change; so does a list that was read before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leaving_meets_an_open_change() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let binh = world.reader("binh").await;
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 6])
        .await;
    let races = [
        // In the same paragraph, somebody else's comment goes and comes back.
        "hide another",
        "restore another",
        // The comment of the person who leaves. It must be told once, and stay gone.
        "hide own",
        "restore own",
        // Two replies under one comment: the number of replies.
        "hide another reply",
        "hide own reply",
    ];
    for (place, race) in (1..).zip(races) {
        let lan = world.reader(&format!("lan{place}")).await;
        let here = story.paragraph(place, "p1");
        // Nobody may write the same text twice within ten minutes, so the race is in it.
        let root = world.write(&binh, here, None, race).await;
        let parent = race.ends_with("reply").then_some(root);
        let text = format!("{race}: bình luận");
        let own = world.write(&lan, here, parent, &text).await;
        let others = world.write(&binh, here, parent, &text).await;
        // One more of the person, so that the numbers change in every race.
        world.write(&lan, here, None, "thêm").await;

        let target = if race.contains("own") { own } else { others };
        let action = race.split(' ').next().unwrap();
        if action == "restore" {
            world.act(Some(&ha), "hide", target).await.must_be(204, "");
        }
        world.counters_are_right(race).await;

        let tx = staff_does(&world, action, &ha, target).await;
        world.close_account(&lan).await;
        let leaving = world.start_forget(&lan);
        world.blocked(1, || leaving.is_finished()).await;
        tx.commit().await.unwrap();
        end(leaving).await;

        world.counters_are_right(race).await;
        world.no_trace_of(&lan, race).await;
        let now = if action == "hide" {
            "hidden staff"
        } else {
            "visible -"
        };
        if target == others {
            assert_eq!(world.state(target).await, now, "{race}");
        } else {
            let state = world.state(target).await;
            assert!(state.is_empty() || state == "deleted -", "{race}: {state}");
        }
    }
}

/// The other way round: the person has left, but the transaction has not ended. New comments
/// and changes wait for it and count from there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_meet_an_open_leaving() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 4])
        .await;
    for (place, race) in (1..).zip(["create", "reply", "hide", "delete"]) {
        let lan = world.reader(&format!("lan{place}")).await;
        let here = story.paragraph(place, "p1");
        let root = world.write(&lan, here, None, "của Lan").await;
        world.write(&lan, here, Some(root), "Lan trả lời").await;
        let others = world.write(&binh, here, Some(root), race).await;
        world.close_account(&lan).await;

        let mut tx = world.open().await;
        community::api::testing::forget_user(
            &mut tx,
            &world.registry,
            world.clock.as_ref(),
            lan.id,
        )
        .await
        .unwrap();
        world.later(MINUTE);
        let text = format!("{race}: mới");
        let other = match race {
            "create" | "reply" => {
                let body = here.body((race == "reply").then_some(others), &text);
                world.start(&binh, "POST", "/comments", Some(&body))
            }
            "hide" => world.start_act(&chi, "hide", others),
            _ => world.start_act(&binh, "delete", others),
        };
        world.blocked(1, || other.is_finished()).await;
        tx.commit().await.unwrap();
        let wanted = if matches!(race, "create" | "reply") {
            201
        } else {
            204
        };
        end(other).await.must_be(wanted, "");

        world.counters_are_right(race).await;
        world.no_trace_of(&lan, race).await;
        // A shell stays while somebody else's reply is there.
        let replies = format!(
            "select coalesce(max(reply_count), 0)::bigint from community.comments
             where id = '{root}'"
        );
        assert_eq!(
            world.number(&replies).await,
            [1, 2, 0, 0][place - 1],
            "{race}"
        );
    }
}

/// A comment that is being written when its writer leaves. It waits for the number of the
/// paragraph, so its row is there but nobody else can see it. Whoever does not wait for it
/// forgets it, and the person stands in the table for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn leaving_waits_for_a_comment_on_its_way() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let lan = world.reader("lan").await;
    let here = world
        .story(&chi, "kiem", "approved", &["published"])
        .await
        .paragraph(1, "p1");
    world.write(&binh, here, None, "đã có").await;

    let held = world.hold_count(here).await;
    let body = here.body(None, "đang gửi");
    let writing = world.start(&lan, "POST", "/comments", Some(&body));
    world.blocked(1, || writing.is_finished()).await;
    world.close_account(&lan).await;
    let leaving = world.start_forget(&lan);
    world.blocked(2, || leaving.is_finished()).await;
    held.commit().await.unwrap();
    end(writing).await.must_be(201, "");
    end(leaving).await;
    world.no_trace_of(&lan, "after the comment").await;
    world.counters_are_right("after the comment").await;
    let visible = "select count(*) from community.comments where state = 'visible'";
    assert_eq!(world.number(visible).await, 1, "only the comment of Bình");

    // A request that was let in before the account was closed and comes even later.
    world.later(MINUTE);
    let late = here.body(None, "quá muộn");
    world
        .refused(
            Some(&lan),
            ("POST", "/comments"),
            Some(&late),
            (403, "auth.forbidden"),
        )
        .await;
}

/// Two people have answered each other and leave at the same moment. Each one has to change
/// the number of replies of the other's comment. Both wait for the test before they go on, so
/// whoever locks the own comments first and the other's later ends in a deadlock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_people_leave_at_once() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let (lan, mai) = (world.reader("lan").await, world.reader("mai").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let (one, two) = (story.paragraph(1, "p1"), story.paragraph(1, "p2"));
    let of_lan = world.write(&lan, one, None, "của Lan").await;
    let of_mai = world.write(&mai, two, None, "của Mai").await;
    let to_mai = world.write(&lan, two, Some(of_mai), "Lan trả lời").await;
    let to_lan = world.write(&mai, one, Some(of_lan), "Mai trả lời").await;
    for (place, root) in [(one, of_lan), (two, of_mai)] {
        world.write(&binh, place, Some(root), "Bình cũng vậy").await;
    }

    let held = world
        .hold(&format!(
            "select id from community.comments where id in ('{to_mai}', '{to_lan}') for update"
        ))
        .await;
    let leaving = [world.start_forget(&lan), world.start_forget(&mai)];
    let done = || leaving.iter().all(|task| task.is_finished());
    world.blocked(2, done).await;
    held.commit().await.unwrap();
    for task in leaving {
        end(task).await;
    }
    world.counters_are_right("both have left").await;
    world.no_trace_of(&lan, "both have left").await;
    world.no_trace_of(&mai, "both have left").await;
    for root in [of_lan, of_mai] {
        assert_eq!(world.state(root).await, "deleted -", "a shell for Bình");
    }
}

/// Two requests for one comment, and both have read it before one of them may change it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_comment_twice_at_once() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let binh = world.reader("binh").await;
    let here = world
        .story(&chi, "kiem", "approved", &["published"])
        .await
        .paragraph(1, "p1");
    let root = world.write(&binh, here, None, "gốc").await;
    let pairs: [(&str, &Person, &str, &Person); 5] = [
        ("hide", &chi, "hide", &ha),
        ("hide", &chi, "delete", &binh),
        ("delete", &binh, "delete", &ha),
        ("restore", &chi, "restore", &ha),
        ("restore", &chi, "delete", &binh),
    ];
    for (first, by, second, and_by) in pairs {
        let name = format!("{first} and {second}");
        let id = world.write(&binh, here, Some(root), &name).await;
        if first == "restore" {
            world.act(Some(&chi), "hide", id).await.must_be(204, "");
        }
        let before = world.events().await.len();
        let sql = format!("select id from community.comments where id = '{id}' for update");
        let held = world.hold(&sql).await;
        let tasks = [
            world.start_act(by, first, id),
            world.start_act(and_by, second, id),
        ];
        let done = || tasks.iter().all(|task| task.is_finished());
        world.blocked(2, done).await;
        held.commit().await.unwrap();
        for task in tasks {
            let answer = end(task).await;
            // Who comes after a deletion finds no comment any more.
            let gone = second == "delete" && answer.code == "comment.not_found";
            assert!(answer.status == 204 || gone, "{name}: {}", answer.text);
        }
        world.counters_are_right(&name).await;
        let state = world.state(id).await;
        if second == "delete" {
            assert_eq!(state, "deleted -", "{name}");
        } else {
            let wanted = if first == "hide" {
                "hidden staff"
            } else {
                "visible -"
            };
            assert_eq!(state, wanted, "{name}");
        }
        let told = world.events().await.len() - before;
        // Restored first and then deleted is two changes, deleted first is none.
        let most = if name == "restore and delete" { 2 } else { 1 };
        assert!(told <= most, "{name}: {told} events");
    }
}

/// The comment that somebody answers is hidden at this moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reply_meets_a_comment_that_goes() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let here = world
        .story(&chi, "kiem", "approved", &["published"])
        .await
        .paragraph(1, "p1");
    let root = world.write(&binh, here, None, "gốc").await;
    let reply = world.write(&binh, here, Some(root), "trả lời").await;
    for (round, target) in [reply, root].into_iter().enumerate() {
        world.later(MINUTE);
        let tx = staff_does(&world, "hide", &ha, target).await;
        let body = here.body(Some(target), &format!("lượt {round}"));
        let answering = world.start(&mai, "POST", "/comments", Some(&body));
        world.blocked(1, || answering.is_finished()).await;
        tx.commit().await.unwrap();
        let answer = end(answering).await;
        answer.must_be(422, "comment.bad_place");
        assert_eq!(answer.fields, json!({"parentId": "invalid"}));
        let of_mai = format!(
            "select count(*) from community.comments where user_id = '{}'",
            mai.id
        );
        assert_eq!(world.number(&of_mai).await, 0);
        world.counters_are_right("after the hiding").await;
    }
}

/// A comment that the walk may use again.
struct Known {
    id: CommentId,
    place: Place,
    writer: usize,
}

struct Step {
    what: &'static str,
    place: Place,
    writer: usize,
    task: tokio::task::JoinHandle<crate::support::Answer>,
}

fn places(story: &Story) -> Vec<Place> {
    vec![
        story.whole(),
        story.chapter(1),
        story.paragraph(1, "p1"),
        story.paragraph(1, "p2"),
        story.chapter(2),
        story.paragraph(2, "p1"),
    ]
}

/// 5,000 random steps of 20 readers, ten at a time, and now and then one of them leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn random_walk_equals_recount() {
    const KINDS: [&str; 6] = ["create", "reply", "edit", "hide", "restore", "delete"];
    let (world, mut random) = (World::new().await, Random::new());
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let story = world
        .story(&chi, "kiem", "approved", &["published", "published"])
        .await;
    let places = places(&story);
    let mut readers = Vec::new();
    for number in 0..20 {
        readers.push(world.reader(&format!("reader{number}")).await);
    }
    let mut known: Vec<Known> = Vec::new();
    let mut done = [0_usize; 6];
    for round in 0..50 {
        // Five steps of one reader in six minutes: never at a limit.
        world.later(6 * MINUTE);
        let leaver = (round % 5 == 4).then(|| random.below(readers.len()));
        for ten in 0..10 {
            let leaving = match leaver {
                Some(place) if ten == 5 => {
                    world.close_account(&readers[place]).await;
                    Some(world.start_forget(&readers[place]))
                }
                _ => None,
            };
            let mut steps = Vec::new();
            for one in 0..10 {
                let writer = (ten * 10 + one) % readers.len();
                let reader = &readers[writer];
                let text = format!("bước {round}.{ten}.{one}");
                let new = known.is_empty() || random.below(100) < 35;
                // Mostly young comments, so that many steps meet each other.
                let young = known.len().min(40);
                let some = known.len() - young.min(1 + random.below(young.max(1)));
                let (what, place, task) = if new {
                    let place = places[random.below(places.len())];
                    let task =
                        world.start(reader, "POST", "/comments", Some(&place.body(None, &text)));
                    ("create", place, task)
                } else {
                    let Known { id, place, writer } = known[some];
                    let owner = &readers[writer];
                    let by = if random.below(2) == 0 { &chi } else { &ha };
                    let (what, task) = match random.below(10) {
                        0..=2 => {
                            let body = place.body(Some(id), &text);
                            (
                                "reply",
                                world.start(reader, "POST", "/comments", Some(&body)),
                            )
                        }
                        3 => {
                            let (path, body) = (format!("/comments/{id}"), json!({"body": text}));
                            ("edit", world.start(owner, "PATCH", &path, Some(&body)))
                        }
                        4..=6 => ("hide", world.start_act(by, "hide", id)),
                        7..=8 => ("restore", world.start_act(by, "restore", id)),
                        _ => ("delete", world.start_act(owner, "delete", id)),
                    };
                    (what, place, task)
                };
                steps.push(Step {
                    what,
                    place,
                    writer,
                    task,
                });
            }
            for step in steps {
                let answer = end(step.task).await;
                let what = step.what;
                let fine = matches!(answer.status, 200 | 201 | 204 | 403 | 404 | 409 | 422);
                assert!(fine, "{what}: {} {}", answer.status, answer.text);
                if answer.status < 300 {
                    done[KINDS.iter().position(|kind| *kind == what).unwrap()] += 1;
                }
                if answer.status == 201 {
                    known.push(Known {
                        id: answer.id(),
                        place: step.place,
                        writer: step.writer,
                    });
                }
            }
            if let Some(leaving) = leaving {
                end(leaving).await;
            }
        }
        if let Some(place) = leaver {
            world.no_trace_of(&readers[place], "the walk").await;
            readers[place] = world.reader(&format!("new{round}")).await;
            known.retain(|comment| comment.writer != place);
        }
        world
            .counters_are_right(&format!("after {} steps", (round + 1) * 100))
            .await;
    }
    for (kind, times) in KINDS.iter().zip(done) {
        assert!(times >= 50, "only {times} times {kind}: {done:?}");
    }
}
