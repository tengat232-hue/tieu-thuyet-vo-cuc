//! Part `fanout`: each follower learns about a chapter once, whatever happens to the jobs.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/NT-01/`.

use std::collections::BTreeSet;
use std::ops::Bound;
use std::time::Duration;

use catalog::api::events::ChapterPublishedV1;
use kernel::{ChapterId, UserId};
use notify::api::testing::next_readers;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{
    NOW, Pause, Random, Statements, World, accounts, break_table, ended, ending, fine,
    follow_author, follow_story, id, in_time, number, reader, repair_table, run, until_blocked,
};

/// Plays a whole run on two lists and checks each step on the way. How many steps it took.
fn play(story: &BTreeSet<UserId>, author: &BTreeSet<UserId>, limit: usize) -> usize {
    let page = |list: &BTreeSet<UserId>, after: Option<UserId>| -> Vec<UserId> {
        let from = after.map_or(Bound::Unbounded, Bound::Excluded);
        list.range((from, Bound::Unbounded))
            .take(limit)
            .copied()
            .collect()
    };
    let what = format!("{} + {} readers by {limit}", story.len(), author.len());
    let (mut told, mut after, mut steps) = (Vec::new(), None, 0);
    loop {
        steps += 1;
        let (of_story, of_author) = (page(story, after), page(author, after));
        let more = of_story.len() == limit || of_author.len() == limit;
        let step = next_readers(&of_story, &of_author, limit);
        assert_eq!(step.next.is_some(), more, "{what}: a full page goes on");
        assert!(step.readers.len() < 2 * limit, "{what}: too many at once");
        told.extend(step.readers.iter().copied());
        let Some(next) = step.next else {
            break;
        };
        assert!(step.readers.len() >= limit, "{what}: a step that is small");
        assert!(after < Some(next), "{what}: the cursor does not grow");
        assert_eq!(step.readers.last(), Some(&next), "{what}: the cursor");
        after = Some(next);
    }
    let wanted: Vec<UserId> = story.union(author).copied().collect();
    assert!(
        told == wanted,
        "{what}: not everybody exactly once, in order"
    );
    steps
}

/// Random people; each follows the story, the author, or both.
fn lists(random: &mut Random, people: usize) -> (BTreeSet<UserId>, BTreeSet<UserId>) {
    let (only_story, both) = (random.below(101), random.below(101));
    let (mut story, mut author) = (BTreeSet::new(), BTreeSet::new());
    for _ in 0..people {
        let person = UserId::from_uuid(random.uuid());
        let twice = random.chance(both);
        let first = random.chance(only_story);
        if twice || first {
            story.insert(person);
        }
        if twice || !first {
            author.insert(person);
        }
    }
    (story, author)
}

#[tokio::test]
async fn equals_set_union() {
    let mut random = Random::new();
    for _ in 0..300 {
        let people = random.below(40);
        let (story, author) = lists(&mut random, people);
        for limit in [1, 2, 7, 1_000] {
            play(&story, &author, limit);
            play(&author, &story, limit);
        }
    }
    for people in [999, 1_000, 1_001, 5_000] {
        let (story, author) = lists(&mut random, people);
        play(&story, &author, 1_000);
        play(&story, &author, 7);
    }
    // Lists of a length beside a page, one behind the other, woven, and the same.
    for (a, b) in [(0, 0), (6, 0), (7, 0), (8, 0), (7, 7), (8, 6), (14, 7), (6, 6)] {
        let list = |from: usize, step: usize, count: usize| -> BTreeSet<UserId> {
            (0..count).map(|n| reader(from + n * step)).collect()
        };
        play(&list(0, 1, a), &list(100, 1, b), 7);
        play(&list(100, 1, a), &list(0, 1, b), 7);
        play(&list(0, 2, a), &list(1, 2, b), 7);
        play(&list(0, 1, a), &list(0, 1, b), 7);
    }
    let seven: BTreeSet<UserId> = (0..7).map(reader).collect();
    assert_eq!(play(&seven, &BTreeSet::new(), 7), 2, "then an empty page");
    assert_eq!(play(&seven, &BTreeSet::new(), 8), 1);

    // The same through the jobs. The author follows the own story.
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=3_300).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    let some = |random: &mut Random, percent: usize| -> Vec<UserId> {
        let mut list = people.clone();
        list.retain(|_| random.chance(percent));
        list
    };
    let (mut story, author) = (some(&mut random, 80), some(&mut random, 60));
    let wanted: Vec<UserId> = story
        .iter()
        .chain(&author)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .copied()
        .collect();
    story.push(w.chi);
    follow_story(&mut w.conn, w.story, &story).await;
    follow_author(&mut w.conn, w.chi, &author).await;
    let (_, sent) = w.publish(1).await;
    w.done(&sent).await;
    let (mut before, mut steps) = (0, 0);
    while let Some(job) = w.waiting().await.pop() {
        w.done(&job).await;
        let rows = w.rows().await;
        assert!(rows - before < 2_000, "{} at once", rows - before);
        assert!(w.waiting().await.len() <= 1, "one step at a time");
        (before, steps) = (rows, steps + 1);
    }
    let most = (wanted.len() + 1) / 1_000 + 1;
    assert!(steps <= most, "{steps} steps instead of {most}");
    assert!(w.told().await == wanted, "not everybody exactly once");
}

#[tokio::test]
async fn crash_between_steps() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=2_300).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;
    let chapter_id = crate::support::chapter(&mut w.conn, w.story, 5).await;
    let event = ChapterPublishedV1 {
        story_id: w.story,
        chapter_id,
        number: 5,
        author_id: w.chi,
    };
    let event_id = Uuid::now_v7();
    let mut job = w.send_as(event_id, &event).await;
    let sent = job.clone();
    for (place, told) in [0, 1_000, 2_000, 2_300].into_iter().enumerate() {
        let before = w.rows().await;
        // The next step cannot be stored: then nobody was told either.
        if place < 3 {
            break_table(&mut w.conn, "platform.jobs").await;
            let result = in_time("a broken step", w.courier.work(&job)).await;
            assert_eq!(ending(&result), "retry", "step {place}");
            repair_table(&mut w.conn, "platform.jobs").await;
            assert_eq!(w.rows().await, before, "told without a next step");
        }
        if place > 0 {
            break_table(&mut w.conn, "notify.notifications").await;
            let result = in_time("a broken step", w.courier.work(&job)).await;
            assert_eq!(ending(&result), "retry", "step {place}");
            repair_table(&mut w.conn, "notify.notifications").await;

            // Killed with the readers written and the transaction open.
            let pause = Pause::at(&w.t, "after insert", "notify.notifications").await;
            let killed = w.courier.start(&job);
            until_blocked(&mut w.conn, 1).await;
            killed.abort();
            assert!(killed.await.is_err(), "the work was cut off");
            pause.end().await;
        }
        assert!(w.after(&job).await.is_empty(), "a step that did not end");

        // Killed after the commit: the same job once more, when a reader has read already.
        fine(in_time("the step", w.courier.work(&job)).await);
        let next = w.after(&job).await;
        assert_eq!(next.len(), usize::from(place < 3), "the step after {place}");
        assert_eq!(w.rows().await, told);
        run(
            &mut w.conn,
            "update notify.notifications set read_at = now()",
        )
        .await;
        fine(in_time("the repeated step", w.courier.work(&job)).await);
        assert_eq!(w.rows().await, told, "told twice by step {place}");
        assert_eq!(w.after(&job).await.len(), next.len(), "the run forks");
        w.finish(&job).await;
        if let Some(next) = next.into_iter().next() {
            job = next;
        }
    }
    assert!(w.told().await == people, "not everybody exactly once");

    // The event comes again when all is done.
    fine(in_time("the old job", w.courier.work(&sent)).await);
    let again = w.send_as(event_id, &event).await;
    w.done(&again).await;
    assert!(w.waiting().await.is_empty(), "the run begins again");
    assert!(w.told().await == people);
}

/// The worker lost its lease, and another one does the same job beside it.
#[tokio::test]
async fn same_job_side_by_side() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=1_200).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;

    let (_, sent) = w.publish(5).await;
    let pause = Pause::at(&w.t, "after insert", "platform.jobs").await;
    let twins = [w.courier.start(&sent), w.courier.start(&sent)];
    until_blocked(&mut w.conn, 2).await;
    pause.end().await;
    for twin in twins {
        fine(ended(twin).await);
    }
    let steps = w.after(&sent).await;
    assert_eq!(steps.len(), 1, "one run for one event");
    w.finish(&sent).await;

    let pause = Pause::at(&w.t, "after insert", "notify.notifications").await;
    let twins = [w.courier.start(&steps[0]), w.courier.start(&steps[0])];
    until_blocked(&mut w.conn, 2).await;
    pause.end().await;
    for twin in twins {
        fine(ended(twin).await);
    }
    assert_eq!(w.after(&steps[0]).await.len(), 1, "one next step");
    w.finish(&steps[0]).await;
    assert_eq!(w.settle().await, 1);
    assert!(w.told().await == people, "not everybody exactly once");
}

/// Ten chapters in any order, with repeats and with the steps of all runs mixed: one line.
#[tokio::test]
async fn ten_chapters_one_row() {
    let mut random = Random::new();
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=1_100).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;
    let mut numbers: Vec<u32> = (41..=50).collect();
    random.shuffle(&mut numbers);
    for number in &numbers {
        w.publish(*number).await;
    }
    let mut old = Vec::new();
    loop {
        let jobs = w.waiting().await;
        if jobs.is_empty() {
            break;
        }
        let job = jobs[random.below(jobs.len())].clone();
        w.done(&job).await;
        old.push(job);
        let repeat = &old[random.below(old.len())];
        fine(in_time("a repeat", w.courier.work(repeat)).await);
    }
    assert_eq!(old.len(), 30, "one event and two steps for each chapter");
    assert!(w.told().await == people, "one row for each reader");
    for person in [1, 1_000, 1_001, 1_100] {
        assert_eq!(w.spans(reader(person)).await, ["41 50 new"], "{numbers:?}");
    }
    let page = w.page(reader(1), "").await;
    let line = &page["items"][0];
    assert_eq!((&line["first"], &line["last"]), (&json!(41), &json!(50)));
    assert_eq!(w.bell(reader(1)).await, json!({"count": 1}));

    // Another story has its own line.
    let chi = w.chi;
    let other = crate::support::story(&mut w.conn, chi, "Trăng Trên Đỉnh Mây").await;
    follow_story(&mut w.conn, other, &[reader(1)]).await;
    let chapter_id = crate::support::chapter(&mut w.conn, other, 7).await;
    w.send(&ChapterPublishedV1 {
        story_id: other,
        chapter_id,
        number: 7,
        author_id: chi,
    })
    .await;
    w.settle().await;
    assert_eq!(w.spans(reader(1)).await, ["41 50 new", "7 7 new"]);
}

#[tokio::test]
async fn two_chapters_side_by_side() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=300).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;
    for number in [6, 5] {
        let (_, sent) = w.publish(number).await;
        w.done(&sent).await;
    }
    let steps = w.waiting().await;
    assert_eq!(steps.len(), 2, "one run for each chapter");
    let pause = Pause::at(&w.t, "after insert", "notify.notifications").await;
    let both = [w.courier.start(&steps[0]), w.courier.start(&steps[1])];
    until_blocked(&mut w.conn, 2).await;
    pause.end().await;
    for one in both {
        fine(ended(one).await);
    }
    assert!(w.told().await == people, "one row for each reader");
    let sql = "select count(*) from notify.notifications
               where payload->>'first' = '5' and payload->>'last' = '6'";
    assert_eq!(number(&mut w.conn, sql).await, 300, "a chapter was lost");
}

#[tokio::test]
async fn hidden_chapter_stops_the_run() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=3_100).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people).await;
    let story = w.story;
    let ways = [
        "update catalog.chapters set state = 'hidden' where id = 'CHAPTER'",
        "update catalog.chapters set state = 'deleted' where id = 'CHAPTER'",
        "update catalog.stories set review_state = 'hidden' where id = 'STORY'",
        "update catalog.stories set deleted_at = now() where id = 'STORY'",
    ];
    for (place, way) in ways.into_iter().enumerate() {
        let (chapter_id, sent) = w.publish(1 + place as u32).await;
        w.done(&sent).await;
        for _ in 0..3 {
            let step = w.waiting().await.pop().expect("a step");
            w.done(&step).await;
        }
        assert_eq!(w.rows().await, 3_000, "three steps");
        let hide = way
            .replace("CHAPTER", &chapter_id.to_string())
            .replace("STORY", &story.to_string());
        run(&mut w.conn, &hide).await;
        assert_eq!(w.settle().await, 1, "{way}: one more job, and it stops");
        assert_eq!(w.rows().await, 3_000, "{way}: told after hiding");

        // Hidden before the run begins.
        run(&mut w.conn, "delete from notify.notifications").await;
        let (late, _) = w.publish(11 + place as u32).await;
        let hide = way
            .replace("CHAPTER", &late.to_string())
            .replace("STORY", &story.to_string());
        run(&mut w.conn, &hide).await;
        w.settle().await;
        assert_eq!(w.rows().await, 0, "{way}: told although hidden");
        let back = "update catalog.stories set review_state = 'approved', deleted_at = null";
        run(&mut w.conn, back).await;
    }
    let (story_id, author_id) = (w.story, w.chi);
    w.send(&ChapterPublishedV1 {
        story_id,
        chapter_id: ChapterId::new(),
        number: 99,
        author_id,
    })
    .await;
    w.settle().await;
    assert_eq!(w.rows().await, 0, "nobody is told about an unknown chapter");
    w.tell_all(100).await;
    assert_eq!(w.rows().await, 3_100, "a visible one is told again");
}

/// The lists are read at the time of the step, and a deleted account gets nothing.
#[tokio::test]
async fn who_is_told() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=1_500).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people[..1_499]).await;
    follow_author(&mut w.conn, w.chi, &[reader(3), reader(1_300)]).await;
    for (person, status) in [(5, "deleted"), (6, "suspended"), (7, "unverified"), (8, "banned")] {
        let person = id(person);
        let sql = format!("update identity.users set status = '{status}' where id = '{person}'");
        run(&mut w.conn, &sql).await;
    }
    let (_, sent) = w.publish(1).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("the first step");
    w.done(&step).await;
    assert_eq!(w.rows().await, 999, "the first page but the deleted one");

    // The one at the cursor, one who was told, one of each list who was not; and a new one.
    let (told, gone) = (id(900), id(1_200));
    let (cursor, last) = (id(1_000), id(1_300));
    let sql = format!(
        "delete from community.story_follows
             where user_id in ('{told}', '{gone}', '{cursor}', '{last}');
         delete from community.author_follows where user_id = '{last}';
         update identity.users set status = 'deleted', deleted_at = now()
             where id = '{}'",
        id(1_400)
    );
    run(&mut w.conn, &sql).await;
    follow_story(&mut w.conn, w.story, &[reader(1_500)]).await;
    w.settle().await;
    let mut wanted = people.clone();
    wanted.retain(|one| ![5, 1_200, 1_300, 1_400].map(reader).contains(one));
    assert!(w.told().await == wanted);

    // The next chapter does not change the line of those who went.
    w.tell_all(2).await;
    for person in [900, 1_000] {
        assert_eq!(w.spans(reader(person)).await, ["1 1 new"], "{person}");
    }
    assert_eq!(w.spans(reader(6)).await, ["1 2 new"]);
}

/// Steps lie 1 s apart by the clock of the job, and last as long as an event is tried.
#[tokio::test]
async fn steps_are_apart() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=2_000).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_author(&mut w.conn, w.chi, &people).await;
    let (_, sent) = w.publish(1).await;
    let mut now = NOW;
    w.done(&sent).await;
    let mut wait = time::Duration::ZERO;
    for place in 0..3 {
        let jobs = w.waiting().await;
        assert_eq!(jobs.len(), 1, "step {place}");
        assert_eq!(jobs[0].kind, "notify.new_chapter_batch");
        assert_eq!(jobs[0].run_at, now + wait, "step {place}");
        assert_eq!(jobs[0].max_attempts, 60, "nobody is left out after an hour");
        w.courier.clock.advance(Duration::from_secs(7));
        now += time::Duration::seconds(7);
        wait = time::Duration::SECOND;
        w.done(&jobs[0]).await;
    }
    assert!(w.waiting().await.is_empty(), "an empty page is the end");
    assert_eq!(w.rows().await, 2_000);
}

/// The biggest step there is costs as many statements as a small one.
#[tokio::test]
async fn step_has_a_fixed_price() {
    let mut w = World::new().await;
    let people: Vec<UserId> = (1..=2_000).map(reader).collect();
    accounts(&mut w.conn, &people).await;
    follow_story(&mut w.conn, w.story, &people[1_000..]).await;
    let counter = Statements::count(&mut w.conn).await;
    let mut prices = Vec::new();
    for (round, readers) in [1_000, 1_999].into_iter().enumerate() {
        if round == 1 {
            // Two lists, woven into each other.
            let clean = "delete from notify.notifications; delete from community.story_follows";
            run(&mut w.conn, clean).await;
            let list = |first: usize| -> Vec<UserId> {
                (first..=2_000).step_by(2).map(reader).collect()
            };
            follow_story(&mut w.conn, w.story, &list(1)).await;
            follow_author(&mut w.conn, w.chi, &list(2)).await;
        }
        let (_, sent) = w.publish(1 + round as u32).await;
        w.done(&sent).await;
        let step = w.waiting().await.pop().expect("a step");
        counter.taken();
        fine(in_time("a step", w.courier.work(&step)).await);
        prices.push(counter.taken());
        assert_eq!(w.rows().await, readers, "readers of one step");
    }
    assert_eq!(prices[0], prices[1], "statements for 1,000 and 1,999");
    assert!(prices[0] <= 12, "{} statements for a step", prices[0]);
}

#[tokio::test]
async fn unreadable_jobs_are_given_up() {
    let mut w = World::new().await;
    accounts(&mut w.conn, &[reader(1)]).await;
    follow_story(&mut w.conn, w.story, &[reader(1)]).await;
    let (_, sent) = w.publish(1).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("a step");

    let mut wrong: Vec<Value> = vec![json!({}), json!([]), Value::Null];
    for (field, value) in [
        ("storyId", json!("x")),
        ("chapterId", Value::Null),
        ("number", json!(-1)),
        ("authorId", json!(5)),
    ] {
        let mut payload = sent.payload.clone();
        payload["eventId"] = json!(Uuid::now_v7());
        payload["data"][field] = value;
        wrong.push(payload);
    }
    for event_id in [json!("x"), Value::Null] {
        let mut payload = sent.payload.clone();
        payload["eventId"] = event_id;
        wrong.push(payload);
    }
    for payload in wrong {
        let result = w.courier.run(&sent.kind, sent.id, payload.clone()).await;
        assert_eq!(ending(&result), "permanent", "{payload}");
    }
    let result = w.courier.run(&step.kind, step.id, json!({})).await;
    assert_eq!(ending(&result), "permanent", "a step without an event");
    assert_eq!(w.after(&step).await.len(), 0);
    assert_eq!(w.rows().await, 0);
    w.done(&step).await;
    assert_eq!(w.told().await, [reader(1)], "the right ones work");
}

/// Spans of all notices together: no chapter is lost between reading and telling.
#[tokio::test]
async fn reading_beside_a_new_chapter() {
    let mut w = World::new().await;
    let (binh, mai) = (reader(1), reader(2));
    accounts(&mut w.conn, &[binh, mai]).await;
    follow_story(&mut w.conn, w.story, &[binh, mai]).await;

    // Read first: the new chapter waits for the mark and then makes a line of its own.
    w.tell_all(1).await;
    let (_, sent) = w.publish(2).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("a step");
    let newest = w.page(binh, "").await["items"][0]["id"].clone();
    let pause = Pause::at(&w.t, "after update", "notify.notifications").await;
    let reading = tokio::spawn(w.read(binh, &json!({"upTo": newest}).to_string()));
    until_blocked(&mut w.conn, 1).await;
    let telling = w.courier.start(&step);
    until_blocked(&mut w.conn, 2).await;
    pause.end().await;
    assert_eq!(ended(reading).await.status, 204);
    fine(ended(telling).await);
    w.finish(&step).await;
    assert_eq!(w.spans(binh).await, ["1 1 read", "2 2 new"]);
    assert_eq!(w.spans(mai).await, ["1 2 new"]);

    // Told first: reading waits, and marks the one line with all its chapters.
    let (_, sent) = w.publish(3).await;
    w.done(&sent).await;
    let step = w.waiting().await.pop().expect("a step");
    let newest = w.page(mai, "").await["items"][0]["id"].clone();
    let pause = Pause::at(&w.t, "after insert", "notify.notifications").await;
    let telling = w.courier.start(&step);
    until_blocked(&mut w.conn, 1).await;
    let reading = tokio::spawn(w.read(mai, &json!({"ids": [newest]}).to_string()));
    until_blocked(&mut w.conn, 2).await;
    pause.end().await;
    fine(ended(telling).await);
    assert_eq!(ended(reading).await.status, 204);
    w.finish(&step).await;
    assert_eq!(w.spans(mai).await, ["1 3 read"]);
    assert_eq!(w.spans(binh).await, ["1 1 read", "2 3 new"]);
    assert_eq!(w.fresh_bell(mai).await, json!({"count": 0}));
    assert_eq!(w.fresh_bell(binh).await, json!({"count": 1}));

    // What is read stays read when the next chapter comes.
    w.tell_all(4).await;
    assert_eq!(w.spans(mai).await, ["1 3 read", "4 4 new"]);
    assert_eq!(w.fresh_bell(mai).await, json!({"count": 1}));
}
