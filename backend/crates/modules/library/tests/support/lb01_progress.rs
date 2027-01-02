//! Reading progress: one rule says which position wins, whatever the order, the clock of
//! the device and the number of repeats.
//!
//! PROTECTED: a module branch must not change this file.

use std::time::Duration;

use kernel::{StoryId, UserId};
use serde_json::{Value, json};
use sqlx::Row;
use time::OffsetDateTime;
use tokio::task::JoinSet;

use crate::site::{
    Dice, FOUND, NO_STORY, NOW, POOL, SAVED, Site, Statements, Story, ask, at, finish,
};

const DAY: i64 = 86_400;

/// One message of a device. `seconds` is its time, counted from the clock of the server.
#[derive(Debug, Clone, Copy)]
struct Update {
    chapter: u32,
    paragraph: Option<&'static str>,
    seconds: i64,
}

const fn update(chapter: u32, paragraph: Option<&'static str>, seconds: i64) -> Update {
    Update {
        chapter,
        paragraph,
        seconds,
    }
}

impl Update {
    fn body(&self) -> Value {
        json!({
            "chapterNumber": self.chapter,
            "paragraphId": self.paragraph,
            "at": at(self.seconds),
        })
    }

    fn item(&self, story: StoryId) -> Value {
        let mut item = self.body();
        item["storyId"] = json!(story);
        item
    }

    /// The rule: the later time, a time in the future counts as now; then the higher
    /// chapter; then the greater paragraph id, byte by byte, and none is the smallest.
    fn key(&self) -> (i64, u32, Option<&'static str>) {
        (self.seconds.min(0), self.chapter, self.paragraph)
    }
}

fn winner(updates: &[Update]) -> Position {
    let (seconds, chapter, paragraph) = updates.iter().map(Update::key).max().expect("updates");
    Position {
        chapter: i32::try_from(chapter).expect("a chapter"),
        paragraph: paragraph.map(str::to_owned),
        read_at: NOW + time::Duration::seconds(seconds),
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Position {
    chapter: i32,
    paragraph: Option<String>,
    read_at: OffsetDateTime,
}

/// What is stored. The entry of the shelf always has the time of the progress.
async fn stored(site: &Site, who: UserId, story: StoryId) -> Option<Position> {
    let row = sqlx::query(
        "select p.chapter_number, p.paragraph_id, p.updated_at, e.last_read_at
         from library.reading_progress p
         left join library.library_entries e using (user_id, story_id)
         where user_id = $1 and story_id = $2",
    )
    .bind(who.as_uuid())
    .bind(story.as_uuid())
    .fetch_optional(&site.look)
    .await
    .expect("read the progress")?;
    let read_at: OffsetDateTime = row.get("updated_at");
    let entry: Option<OffsetDateTime> = row.get("last_read_at");
    assert_eq!(entry, Some(read_at), "the shelf has another time");
    Some(Position {
        chapter: row.get("chapter_number"),
        paragraph: row.get("paragraph_id"),
        read_at,
    })
}

async fn save(site: &Site, who: UserId, story: StoryId, update: Update) {
    let path = format!("/me/progress/{story}");
    let answer = site.send(who, "PUT", path, update.body()).await;
    assert_eq!(answer.seen(), SAVED, "{update:?}: {}", answer.text);
}

/// All orders of 0 to `n` - 1.
fn orders(n: usize) -> Vec<Vec<usize>> {
    if n == 0 {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for shorter in orders(n - 1) {
        for place in 0..n {
            let mut order = shorter.clone();
            order.insert(place, n - 1);
            all.push(order);
        }
    }
    all
}

#[tokio::test]
async fn merge_is_semilattice() {
    let site = Site::new().await;
    let story = site.story("Kiếm Tôn Vô Cực", 20).await;
    // Three devices: one is a day behind, one is right, one is a day ahead.
    let updates = [
        update(9, Some("p9"), -DAY - 50),
        update(4, Some("p1"), -40),
        update(7, Some("Zz"), DAY - 30),
        update(11, None, -DAY - 20),
        update(5, Some("p2"), -10),
        update(7, Some("aa"), DAY - 5),
    ];
    let expected = winner(&updates);
    assert_eq!(expected.paragraph.as_deref(), Some("aa"));
    assert_eq!(expected.read_at, NOW, "the future is cut to now");

    let all = orders(updates.len());
    assert_eq!(all.len(), 720);
    for (round, chunk) in all.chunks(POOL).enumerate() {
        let mut running = JoinSet::new();
        for (place, order) in chunk.iter().enumerate() {
            let (app, order, who) = (site.app.clone(), order.clone(), UserId::new());
            let path = format!("/me/progress/{}", story.id);
            running.spawn(async move {
                let mut burst = JoinSet::new();
                for (step, one) in order.iter().enumerate() {
                    if round % 8 == 0 {
                        // All at the same moment.
                        let body = updates[*one].body();
                        burst.spawn(ask(app.clone(), Some(who), "PUT", path.clone(), body));
                        continue;
                    }
                    // One of them comes a second time, later than others.
                    let again = (step == 3 + place % 3).then(|| order[place % 3]);
                    for one in [Some(*one), again].into_iter().flatten() {
                        let body = updates[one].body();
                        let answer = ask(app.clone(), Some(who), "PUT", path.clone(), body).await;
                        assert_eq!(answer.seen(), SAVED, "{}", answer.text);
                    }
                }
                let answers = finish(burst).await;
                assert!(answers.iter().all(|a| a.seen() == SAVED), "{answers:?}");
            });
        }
        running.join_all().await;
    }
    let ends: Vec<(i32, Option<String>, OffsetDateTime, i64)> = sqlx::query_as(
        "select chapter_number, paragraph_id, updated_at, count(*)
         from library.reading_progress group by 1, 2, 3",
    )
    .fetch_all(&site.look)
    .await
    .expect("the ends");
    let one_end = (expected.chapter, expected.paragraph, expected.read_at, 720);
    assert_eq!(ends, [one_end], "one end for every order");

    // The clock that is a day ahead has not won for ever.
    let who = UserId::new();
    save(&site, who, story.id, updates[5]).await;
    site.clock.advance(Duration::from_secs(1));
    save(&site, who, story.id, update(3, None, 1)).await;
    let now = stored(&site, who, story.id).await.expect("progress");
    assert_eq!((now.chapter, now.paragraph), (3, None), "an older chapter");
    assert_eq!(now.read_at, NOW + time::Duration::seconds(1));
}

/// Small sets with many equal times, against the simple rule above: one by one in two
/// orders, and all in one merge.
#[tokio::test]
async fn equal_times_have_one_winner() {
    let site = Site::new().await;
    let story = site.story("Hòa", 3).await;
    for seed in 0..60_u64 {
        let mut dice = Dice(seed);
        let mut updates: Vec<Update> = (0..6)
            .map(|_| Update {
                chapter: 1 + u32::try_from(dice.roll(3)).expect("small"),
                paragraph: [None, Some("a"), Some("B"), Some("b-1")][dice.roll(4)],
                seconds: i64::try_from(dice.roll(4)).expect("small") - 2,
            })
            .collect();
        let expected = Some(winner(&updates));
        for _ in 0..2 {
            dice.shuffle(&mut updates);
            let who = UserId::new();
            for update in &updates {
                save(&site, who, story.id, *update).await;
            }
            let end = stored(&site, who, story.id).await;
            assert_eq!(end, expected, "seed {seed}: {updates:?}");
        }
        let who = UserId::new();
        let items: Vec<Value> = updates.iter().map(|u| u.item(story.id)).collect();
        let answer = site
            .send(who, "POST", "/me/progress/merge", json!({"items": items}))
            .await;
        assert_eq!(answer.seen(), FOUND, "{}", answer.text);
        let end = stored(&site, who, story.id).await;
        assert_eq!(end, expected, "seed {seed}, one merge: {updates:?}");
    }
}

/// The second message waits for the first one. Whoever reads first and writes later loses
/// the newer position here, every time.
#[tokio::test]
async fn two_devices_at_once() {
    let site = Site::new().await;
    let story = site.story("Hai máy", 9).await;
    let (older, newer) = (update(8, Some("p2"), -20), update(5, Some("p1"), -10));
    for order in [[older, newer], [newer, older]] {
        let who = UserId::new();
        save(&site, who, story.id, update(1, None, -60)).await;
        let mut hold = site.look.begin().await.expect("a transaction");
        sqlx::query("select 1 from library.reading_progress where user_id = $1 for update")
            .bind(who.as_uuid())
            .execute(&mut *hold)
            .await
            .expect("hold the row");
        let mut running = JoinSet::new();
        for (sent, one) in (1..).zip(order) {
            let path = format!("/me/progress/{}", story.id);
            running.spawn(ask(site.app.clone(), Some(who), "PUT", path, one.body()));
            site.waiting(sent).await;
        }
        hold.rollback().await.expect("let go");
        let answers = finish(running).await;
        assert!(answers.iter().all(|a| a.seen() == SAVED), "{answers:?}");
        let end = stored(&site, who, story.id).await;
        assert_eq!(end, Some(winner(&order)), "{order:?}");
    }

    // Two merges name the same stories in opposite orders: nobody waits for ever.
    let who = UserId::new();
    let mut stories = Vec::new();
    for title in ["Một", "Hai", "Ba"] {
        stories.push(site.story(title, 9).await.id);
    }
    stories.sort_by_key(StoryId::as_uuid);
    for story in &stories {
        save(&site, who, *story, update(1, None, -60)).await;
    }
    let mut hold = site.look.begin().await.expect("a transaction");
    sqlx::query(
        "select 1 from library.reading_progress
         where user_id = $1 and story_id = $2 for update",
    )
    .bind(who.as_uuid())
    .bind(stories[1].as_uuid())
    .execute(&mut *hold)
    .await
    .expect("hold the middle row");
    let mut running = JoinSet::new();
    for (sent, one) in (1..).zip([older, newer]) {
        stories.reverse();
        let items: Vec<Value> = stories.iter().map(|story| one.item(*story)).collect();
        let (path, body) = ("/me/progress/merge".to_owned(), json!({"items": items}));
        running.spawn(ask(site.app.clone(), Some(who), "POST", path, body));
        site.waiting(sent).await;
    }
    hold.rollback().await.expect("let go");
    let answers = finish(running).await;
    assert!(answers.iter().all(|a| a.seen() == FOUND), "{answers:?}");
    for story in stories {
        let end = stored(&site, who, story).await;
        assert_eq!(end, Some(winner(&[older, newer])));
    }
}

#[tokio::test]
async fn guest_data_twice_equals_once() {
    let site = Site::new().await;
    let who = UserId::new();
    let closed = site.closed_stories().await;
    let mut stories: Vec<Story> = Vec::new();
    for number in 0..195 {
        stories.push(site.story(&format!("Truyện {number}"), 1).await);
    }
    // The account has something newer, something older, and something of its own.
    save(&site, who, stories[0].id, update(7, Some("p1"), -10)).await;
    save(&site, who, stories[1].id, update(7, Some("p1"), -30)).await;
    site.put(who, &stories[1], json!({"isFavorite": true}))
        .await;
    let own = site.story("Của tài khoản", 1).await;
    save(&site, who, own.id, update(2, None, -90)).await;
    let other = UserId::new();
    save(&site, other, stories[1].id, update(6, None, -90)).await;

    let guest = update(3, Some("p2"), -20);
    let mut items: Vec<Value> = stories.iter().map(|s| guest.item(s.id)).collect();
    for (place, (_, id)) in closed.iter().enumerate() {
        items.insert(place * 30, guest.item(*id));
    }
    assert_eq!(items.len(), 200);
    let skipped: Vec<StoryId> = closed.iter().map(|(_, id)| *id).collect();

    // One too many: nothing is taken.
    let before = site.picture().await;
    let mut many = items.clone();
    many.push(guest.item(own.id));
    let path = "/me/progress/merge";
    let answer = site.send(who, "POST", path, json!({"items": many})).await;
    answer.blames(json!({"items": "too_many"}));
    // One wrong item: nothing is taken either, and its place is named.
    let mut wrong = items[..5].to_vec();
    wrong[3]["chapterNumber"] = json!(0);
    wrong[4]["paragraphId"] = json!("p 1");
    let answer = site.send(who, "POST", path, json!({"items": wrong})).await;
    answer.blames(json!({"3.chapterNumber": "too_small", "4.paragraphId": "invalid"}));
    assert_eq!(site.picture().await, before, "nothing may change");

    let counter = Statements::count(&site).await;
    let answer = site.send(who, "POST", path, json!({"items": items})).await;
    let taken = counter.taken();
    drop(counter);
    assert_eq!(answer.seen(), FOUND, "{}", answer.text);
    assert_eq!(answer.body, json!({"skipped": skipped}));
    assert!(taken <= 12, "{taken} statements for 200 stories");
    let kept = winner(&[update(7, Some("p1"), -10)]);
    assert_eq!(stored(&site, who, stories[0].id).await, Some(kept));
    for story in &stories[1..] {
        let end = stored(&site, who, story.id).await;
        assert_eq!(end, Some(winner(&[guest])));
    }
    let own_end = stored(&site, who, own.id).await;
    assert_eq!(own_end, Some(winner(&[update(2, None, -90)])));
    let other_end = stored(&site, other, stories[1].id).await;
    assert_eq!(other_end, Some(winner(&[update(6, None, -90)])));
    for (what, id) in &closed {
        assert_eq!(stored(&site, who, *id).await, None, "{what}");
    }
    // The flags stay, and a story from the guest is not put on the shelf by itself.
    let flags = "select count(*) from library.library_entries where is_favorite or in_reading";
    assert_eq!(site.number(flags).await, 1);
    // The chapter of the guest counts as read, also where the newer position stays.
    let marks = "select count(*) from library.story_reads
                 where get_bit(read_bitmap, 2) = 1 and bit_count(read_bitmap) = 1";
    assert_eq!(site.number(marks).await, 195);

    let once = site.picture().await;
    site.clock.advance(Duration::from_secs(1_200));
    let again = site.send(who, "POST", path, json!({"items": items})).await;
    assert_eq!(again, answer);
    assert_eq!(site.picture().await, once, "twice is not once");

    // A story that is named twice is skipped once; nothing at all is fine too.
    let twice = vec![guest.item(skipped[0]), guest.item(skipped[0])];
    let answer = site.send(who, "POST", path, json!({"items": twice})).await;
    assert_eq!(answer.body, json!({"skipped": [skipped[0]]}));
    let answer = site.send(who, "POST", path, json!({"items": []})).await;
    assert_eq!((answer.status, answer.body), (200, json!({"skipped": []})));
}

#[tokio::test]
async fn refused_changes_nothing() {
    let site = Site::new().await;
    let who = UserId::new();
    let story = site.story("Đúng", 2).await;
    let path = format!("/me/progress/{}", story.id);

    // At the limits. A chapter need not exist: it may have been taken away meanwhile.
    for (seconds, chapter, paragraph) in [
        (-9, 1, json!("a")),
        (-8, 20_000, json!("Ab_-56789012")),
        (-7, 2, Value::Null),
    ] {
        let body = json!({"chapterNumber": chapter, "paragraphId": paragraph, "at": at(seconds)});
        let answer = site.send(who, "PUT", path.clone(), body).await;
        assert_eq!(answer.seen(), SAVED, "{chapter} {paragraph}");
        let end = stored(&site, who, story.id).await.expect("progress");
        assert_eq!((end.chapter, json!(end.paragraph)), (chapter, paragraph));
    }
    // Saving a position marks no chapter as read: this is the work of `mark_read`.
    let marks = "select count(*) from library.story_reads";
    assert_eq!(site.number(marks).await, 0);

    let before = site.picture().await;
    for (chapter, paragraph, fields) in [
        (0, "p1", json!({"chapterNumber": "too_small"})),
        (20_001, "p1", json!({"chapterNumber": "too_large"})),
        (1, "", json!({"paragraphId": "invalid"})),
        (1, "Ab_-567890123", json!({"paragraphId": "invalid"})),
        (1, "đoạn", json!({"paragraphId": "invalid"})),
        (
            0,
            "p 1",
            json!({"chapterNumber": "too_small", "paragraphId": "invalid"}),
        ),
    ] {
        let body = json!({"chapterNumber": chapter, "paragraphId": paragraph, "at": at(0)});
        let answer = site.send(who, "PUT", path.clone(), body).await;
        answer.blames(fields);
    }
    for body in [json!({}), json!({"chapterNumber": 1, "at": "heute"})] {
        let answer = site.send(who, "PUT", path.clone(), body).await;
        assert!((400..=422).contains(&answer.status), "{}", answer.text);
    }
    // Who asks for a hidden story learns no more than about one that never was.
    let body = update(1, None, 0).body();
    let mut answers = Vec::new();
    for (what, id) in site.closed_stories().await {
        let path = format!("/me/progress/{id}");
        let answer = site.send(who, "PUT", path, body.clone()).await;
        assert_eq!(answer.seen(), NO_STORY, "{what}");
        answers.push(answer);
    }
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");

    // A guest has no shelf.
    let id = story.id;
    for (method, path) in [
        ("PUT", path),
        ("POST", "/me/progress/merge".to_owned()),
        ("GET", "/me/library".to_owned()),
        ("GET", "/me/library/recent".to_owned()),
        ("PUT", format!("/me/library/{id}")),
        ("DELETE", format!("/me/library/{id}")),
        ("GET", "/me/bookmarks".to_owned()),
        ("POST", "/me/bookmarks".to_owned()),
        ("DELETE", format!("/me/bookmarks/{id}")),
    ] {
        let answer = ask(site.app.clone(), None, method, path.clone(), body.clone()).await;
        assert_eq!(answer.seen(), (401, "auth.required"), "{method} {path}");
    }
    assert_eq!(site.picture().await, before, "nothing may change");
}
