//! Bookmarks: the limit, the same place twice, and chapters that change or go away.
//!
//! PROTECTED: a module branch must not change this file.

use std::time::Duration;

use kernel::{ChapterId, UserId};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::site::{Answer, FOUND, NOW, Site, Statements, ask, at, finish};

const PATH: &str = "/me/bookmarks";
const FULL: (u16, &str) = (409, "library.bookmarks_full");
const UNKNOWN: (u16, &str) = (404, "library.bookmark_not_found");
const NO_CHAPTER: (u16, &str) = (404, "catalog.chapter_not_found");

fn place(chapter: ChapterId, paragraph: &str) -> Value {
    json!({"chapterId": chapter, "paragraphId": paragraph})
}

/// `count` bookmarks in one chapter, at the paragraphs `b1`, `b2` and so on. Ten of them
/// always have the same time.
async fn fill(site: &Site, who: UserId, chapter: ChapterId, count: i32) {
    sqlx::query(
        "insert into library.bookmarks (id, user_id, chapter_id, paragraph_id, created_at)
         select gen_random_uuid(), $1, $2, 'b' || n,
             $3::timestamptz - interval '1 minute' * (n / 10 + 1)
         from generate_series(1, $4) n",
    )
    .bind(who.as_uuid())
    .bind(chapter.as_uuid())
    .bind(NOW)
    .bind(count)
    .execute(&site.look)
    .await
    .expect("fill the bookmarks");
}

async fn count(site: &Site, who: UserId) -> i64 {
    let sql = format!("select count(*) from library.bookmarks where user_id = '{who}'");
    site.number(&sql).await
}

fn post(running: &mut JoinSet<Answer>, site: &Site, who: UserId, body: Value) {
    let app = site.app.clone();
    running.spawn(ask(app, Some(who), "POST", PATH.to_owned(), body));
}

/// How many were saved, and how many were refused because of the limit.
fn split(answers: &[Answer]) -> (usize, usize) {
    let of = |seen: (u16, &str)| answers.iter().filter(|a| a.seen() == seen).count();
    (of(FOUND), of(FULL))
}

#[tokio::test]
async fn limit_in_parallel() {
    let site = Site::new().await;
    let story = site.story("Đánh dấu", 2).await;
    let [chapter, next] = story.chapters[..] else {
        panic!("two chapters");
    };

    let who = UserId::new();
    fill(&site, who, chapter, 490).await;
    let mut running = JoinSet::new();
    for number in 0..20 {
        post(&mut running, &site, who, place(next, &format!("n{number}")));
    }
    let answers = finish(running).await;
    assert_eq!(split(&answers), (10, 10), "{answers:?}");
    assert_eq!(count(&site, who).await, 500);

    // The same race, made certain: five requests have all counted before one is stored.
    let mai = UserId::new();
    fill(&site, mai, chapter, 498).await;
    let gate = site.close_gate("library.bookmarks").await;
    let mut running = JoinSet::new();
    for number in 0..5 {
        post(&mut running, &site, mai, place(next, &format!("n{number}")));
    }
    site.waiting(5).await;
    gate.open().await;
    let answers = finish(running).await;
    assert_eq!(split(&answers), (2, 3), "{answers:?}");
    assert_eq!(count(&site, mai).await, 500);

    // A full list takes a new note for a place that it has, and nothing else.
    let mut body = place(chapter, "b7");
    body["note"] = json!("mới");
    let answer = site.send(mai, "POST", PATH, body).await;
    assert_eq!(answer.seen(), FOUND, "{}", answer.text);
    let before = site.picture().await;
    let answer = site.send(mai, "POST", PATH, place(next, "p2")).await;
    assert_eq!(answer.seen(), FULL);
    assert_eq!(site.picture().await, before, "nothing may change");
    // The limit belongs to one person, and a deleted bookmark makes room.
    let other = site
        .send(UserId::new(), "POST", PATH, place(next, "p2"))
        .await;
    assert_eq!(other.seen(), FOUND);
    let id = site.get(mai, PATH).await["items"][0]["id"].clone();
    let path = format!("{PATH}/{}", id.as_str().expect("an id"));
    let gone = site.send(mai, "DELETE", path, Value::Null).await;
    assert_eq!((gone.status, gone.text.as_str()), (204, ""));
    let answer = site.send(mai, "POST", PATH, place(next, "p2")).await;
    assert_eq!(answer.seen(), FOUND);
    assert_eq!(count(&site, mai).await, 500);
}

#[tokio::test]
async fn same_place_is_one_row() {
    let site = Site::new().await;
    let story = site.story("Một chỗ", 2).await;
    let chapter = story.chapters[0];
    for body in [place(chapter, "p1"), json!({"chapterId": chapter})] {
        // Twice at the same moment: both have looked before one is stored.
        let who = UserId::new();
        let gate = site.close_gate("library.bookmarks").await;
        let mut running = JoinSet::new();
        for _ in 0..2 {
            post(&mut running, &site, who, body.clone());
        }
        site.waiting(2).await;
        gate.open().await;
        let answers = finish(running).await;
        assert_eq!(split(&answers), (2, 0), "{answers:?}");
        assert_eq!(answers[0].body, answers[1].body, "one id");
        assert_eq!(count(&site, who).await, 1, "{body}");

        // The newer note replaces the old one; without a note the old one stays. Id and
        // time stay too.
        site.clock.advance(Duration::from_secs(60));
        let created = site.get(who, PATH).await["items"][0]["createdAt"].clone();
        for (note, kept) in [
            (json!("  đầu\r\ntiên "), "đầu\ntiên"),
            (json!("sau"), "sau"),
            (Value::Null, "sau"),
            (json!(" \n "), "sau"),
        ] {
            let mut body = body.clone();
            body["note"] = note;
            let answer = site.send(who, "POST", PATH, body).await;
            assert_eq!(answer.body, answers[0].body, "the same id");
            let list = site.get(who, PATH).await;
            assert_eq!(list["items"].as_array().map(Vec::len), Some(1));
            assert_eq!(list["items"][0]["note"], kept);
            assert_eq!(list["items"][0]["createdAt"], created);
        }
    }
    // Another paragraph, another chapter and the chapter itself are other places.
    let who = UserId::new();
    for body in [
        place(chapter, "p1"),
        place(chapter, "p2"),
        place(story.chapters[1], "p1"),
        json!({"chapterId": chapter, "paragraphId": null}),
    ] {
        let answer = site.send(who, "POST", PATH, body).await;
        assert_eq!(answer.seen(), FOUND);
    }
    assert_eq!(count(&site, who).await, 4);
}

#[tokio::test]
async fn refused_changes_nothing() {
    let site = Site::new().await;
    let (binh, mai) = (UserId::new(), UserId::new());
    let story = site.story("Từ chối", 1).await;
    let chapter = story.chapters[0];

    // 200 characters, not bytes; composed and decomposed letters count the same.
    for (paragraph, letter) in [("p1", "ế"), ("p2", "e\u{302}\u{301}"), ("gone", "🐉")] {
        let mut body = place(chapter, paragraph);
        body["note"] = json!(letter.repeat(200));
        let answer = site.send(binh, "POST", PATH, body).await;
        assert_eq!(answer.seen(), FOUND, "{paragraph}: {}", answer.text);
    }
    let before = site.picture().await;
    for (paragraph, note, fields) in [
        ("p1", "ế".repeat(201), json!({"note": "too_long"})),
        ("p1", "a\u{0}b".to_owned(), json!({"note": "invalid"})),
        ("p1", "a\u{202e}b".to_owned(), json!({"note": "invalid"})),
        ("p 1", String::new(), json!({"paragraphId": "invalid"})),
        ("", String::new(), json!({"paragraphId": "invalid"})),
        (
            "1234567890123",
            String::new(),
            json!({"paragraphId": "invalid"}),
        ),
    ] {
        let mut body = place(chapter, paragraph);
        body["note"] = json!(note);
        site.send(binh, "POST", PATH, body).await.blames(fields);
    }

    // A chapter that nobody may see looks like one that never was.
    let mut closed = vec![ChapterId::new()];
    let hidden = site.story("Chương ẩn", 3).await;
    for (chapter, state) in hidden.chapters.iter().zip(["hidden", "deleted", "draft"]) {
        let sql = format!("update catalog.chapters set state = '{state}' where id = '{chapter}'");
        site.sql(&sql).await;
        closed.push(*chapter);
    }
    let whole = site.story("Truyện ẩn", 1).await;
    site.change(&whole, "review_state = 'hidden'").await;
    closed.push(whole.chapters[0]);
    let mut answers = Vec::new();
    for chapter in closed {
        let answer = site.send(binh, "POST", PATH, place(chapter, "p1")).await;
        assert_eq!(answer.seen(), NO_CHAPTER);
        answers.push(answer);
    }
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");

    // A foreign bookmark looks like one that never was.
    let id = site.get(binh, PATH).await["items"][0]["id"].clone();
    let path = format!("{PATH}/{}", id.as_str().expect("an id"));
    let foreign = site.send(mai, "DELETE", path.clone(), Value::Null).await;
    let unknown = format!("{PATH}/{}", Uuid::now_v7());
    let unknown = site.send(mai, "DELETE", unknown, Value::Null).await;
    assert_eq!(foreign.seen(), UNKNOWN);
    assert_eq!(foreign, unknown);
    assert_eq!(site.get(mai, PATH).await["items"], json!([]));
    assert_eq!(site.picture().await, before, "nothing may change");

    let gone = site.send(binh, "DELETE", path.clone(), Value::Null).await;
    assert_eq!(gone.status, 204);
    assert_eq!(count(&site, binh).await, 2, "only this one");
    let again = site.send(binh, "DELETE", path, Value::Null).await;
    assert_eq!(again, unknown);
}

#[tokio::test]
async fn list_follows_the_chapter() {
    let site = Site::new().await;
    let who = UserId::new();
    let title = "Kie\u{302}\u{301}m 🐉 <script>";
    let story = site.story(title, 3).await;
    let mut ids = Vec::new();
    for (chapter, paragraph) in [(0, json!("p2")), (1, json!("gone")), (2, Value::Null)] {
        let body = json!({
            "chapterId": story.chapters[chapter],
            "paragraphId": paragraph,
            "note": "ghi",
        });
        let answer = site.send(who, "POST", PATH, body).await;
        ids.push(answer.body["id"].clone());
        site.clock.advance(Duration::from_secs(1));
    }
    let item = |place: usize, number: i32, name: &str, paragraph: Value| {
        json!({
            "id": ids[place],
            "story": {"id": story.id, "slug": story.slug, "title": title},
            "chapterNumber": number,
            "chapterTitle": name,
            "paragraphId": paragraph,
            "note": "ghi",
            "createdAt": at(i64::try_from(place).expect("small")),
        })
    };
    // The newest first. A paragraph that is gone leads to the start of the chapter.
    let list = site.get(who, PATH).await;
    let mut expected = json!({"items": [
        item(2, 3, "Chương 3", Value::Null),
        item(1, 2, "Chương 2", Value::Null),
        item(0, 1, "Chương 1", json!("p2")),
    ], "nextCursor": null});
    assert_eq!(list, expected);

    // The bookmark keeps the chapter, not its number. A chapter that is gone says nothing
    // about itself.
    let [first, second, _] = story.chapters[..] else {
        panic!("three chapters");
    };
    site.sql(&format!(
        "update catalog.chapters set state = 'hidden', title = 'lộ' where id = '{second}';
         update catalog.chapters set number = 12, title = 'Tên mới' where id = '{first}'"
    ))
    .await;
    expected["items"][1] = item(1, 0, "", Value::Null);
    expected["items"][2] = item(0, 12, "Tên mới", json!("p2"));
    assert_eq!(site.get(who, PATH).await, expected);

    // The story is gone: its title stays, without a link.
    for change in ["review_state = 'hidden'", "deleted_at = now()"] {
        site.change(&story, change).await;
        for place in 0..3 {
            let mut gone = item(2 - place, 0, "", Value::Null);
            gone["story"]["slug"] = Value::Null;
            expected["items"][place] = gone;
        }
        assert_eq!(site.get(who, PATH).await, expected, "{change}");
    }
}

#[tokio::test]
async fn pages_are_complete() {
    let site = Site::new().await;
    let (who, other) = (UserId::new(), UserId::new());
    let story = site.story("Nhiều", 20).await;
    fill(&site, who, story.chapters[0], 40).await;
    fill(&site, other, story.chapters[0], 30).await;
    let sorted: Vec<Uuid> = sqlx::query_scalar(
        "select id from library.bookmarks where user_id = $1 order by created_at desc, id desc",
    )
    .bind(who.as_uuid())
    .fetch_all(&site.look)
    .await
    .expect("sort");
    let items = site.walk(who, "/me/bookmarks?").await;
    let listed: Vec<Value> = items.iter().map(|item| item["id"].clone()).collect();
    assert_eq!(json!(listed), json!(sorted));

    // The last one of a page goes away: the next page starts where it would have started.
    let page = site.get(who, PATH).await;
    let cursor = page["nextCursor"].as_str().expect("a next page");
    let path = format!("{PATH}/{}", sorted[19]);
    let gone = site.send(who, "DELETE", path, Value::Null).await;
    assert_eq!(gone.status, 204);
    let next = site.get(who, format!("{PATH}?cursor={cursor}")).await;
    assert_eq!(next["items"][0]["id"], json!(sorted[20]));
    for cursor in ["", "x", "bnVsbA"] {
        let path = format!("{PATH}?cursor={cursor}");
        let answer = site.send(who, "GET", path, Value::Null).await;
        assert_eq!(answer.seen(), (422, "pagination.bad_cursor"), "{cursor:?}");
    }

    // A page of 20 different chapters.
    let many = UserId::new();
    for chapter in &story.chapters {
        let answer = site.send(many, "POST", PATH, place(*chapter, "p1")).await;
        assert_eq!(answer.seen(), FOUND);
    }
    let counter = Statements::count(&site).await;
    let page = site.get(many, PATH).await;
    let taken = counter.taken();
    drop(counter);
    assert_eq!(page["items"].as_array().map(Vec::len), Some(20));
    assert!(page["nextCursor"].is_null(), "a full last page");
    assert!(taken <= 23, "{taken} statements for a page");
}
