//! Writing, changing and deleting comments.
//!
//! PROTECTED: a module branch must not change this file.

use std::time::Duration;

use community::api::comment_refs;
use governance::api::{Flag, SettingKey, set_flag, set_setting};
use kernel::{Capability, CommentId, StoryId};
use serde_json::{Value, json};

use crate::support::{Answer, MICRO, MINUTE, Person, Place, SECOND, World, end};

const HOUR: Duration = Duration::from_secs(3_600);
const POST: (&str, &str) = ("POST", "/comments");

/// Whose comment stands where, as the row says.
async fn row(world: &World, id: CommentId) -> Value {
    sqlx::query_scalar(
        "select to_jsonb(c) - 'id' - 'created_at' from community.comments c where id = $1",
    )
    .bind(id)
    .fetch_one(&mut *world.conn().await)
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn place_must_match() {
    let world = World::new().await;
    let (chi, dung) = (world.author("chi").await, world.author("dung").await);
    let binh = world.reader("binh").await;
    let chapters = [
        "published",
        "published",
        "draft",
        "hidden",
        "scheduled",
        "deleted",
    ];
    let story = world.story(&chi, "kiem", "approved", &chapters).await;
    let other = world.story(&dung, "khac", "approved", &["published"]).await;

    // Every kind of place, and one reply in each.
    let places = [
        (story.whole(), json!(null)),
        (story.chapter(1), json!(1)),
        (story.paragraph(2, "c2"), json!(2)),
    ];
    let mut roots = Vec::new();
    for (place, number) in &places {
        let text = format!("nơi số {}", roots.len());
        world.later(MINUTE);
        let answer = world.post(&binh, &place.body(None, &text)).await;
        answer.must_be(201, "");
        assert_eq!(answer.body["chapterNumber"], *number);
        assert_eq!(answer.body["paragraphId"], json!(place.paragraph));
        let wanted = json!({
            "story_id": story.id, "chapter_id": place.chapter, "paragraph_id": place.paragraph,
            "parent_id": null, "user_id": binh.id, "story_author_id": chi.id, "body": text,
            "state": "visible", "hidden_by": null, "is_author_reply": false, "reply_count": 0,
            "edited_at": null,
        });
        assert_eq!(row(&world, answer.id()).await, wanted);
        roots.push(answer.id());
    }
    let (on_story, on_chapter, on_paragraph) = (roots[0], roots[1], roots[2]);
    for ((place, _), root) in places.iter().zip(&roots) {
        let reply = world
            .write(&binh, *place, Some(*root), &format!("đáp {root}"))
            .await;
        assert_eq!(row(&world, reply).await["parent_id"], json!(root));
    }

    // A paragraph that the newest version does not have. Its old comments stay.
    let removed = story.paragraph(2, "p2");
    let old = world.write(&binh, removed, None, "sắp mất đoạn").await;
    world
        .rewrite(story.chapters[1], &chi, &["p1", "c2", "new"])
        .await;
    world
        .write(&binh, story.paragraph(2, "new"), None, "đoạn mới")
        .await;

    let (hidden, gone) = {
        let hidden = world.write(&binh, story.chapter(1), None, "bị ẩn").await;
        world.act(Some(&chi), "hide", hidden).await.must_be(204, "");
        let gone = world.write(&binh, story.chapter(1), None, "bị xóa").await;
        world
            .act(Some(&binh), "delete", gone)
            .await
            .must_be(204, "");
        (hidden, gone)
    };
    let of_other = world
        .write(&dung, other.chapter(1), None, "truyện khác")
        .await;
    world.later(MINUTE);

    let paragraph = json!({"paragraphId": "invalid"});
    let parent = json!({"parentId": "invalid"});
    let long: &'static str = "p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1p1";
    let bad: [(Place, Option<CommentId>, &Value); 16] = [
        (story.paragraph(1, "c2"), None, &paragraph),
        (story.paragraph(1, "p9"), None, &paragraph),
        (story.paragraph(1, "P1"), None, &paragraph),
        (story.paragraph(1, " p1"), None, &paragraph),
        (story.paragraph(1, ""), None, &paragraph),
        (story.paragraph(1, "%"), None, &paragraph),
        // PostgreSQL knows no such character in a text.
        (story.paragraph(1, "p1\0"), None, &paragraph),
        (story.paragraph(1, long), None, &paragraph),
        (removed, None, &paragraph),
        // The parent stands in another paragraph, chapter or story, or on the whole.
        (story.paragraph(2, "p1"), Some(on_paragraph), &parent),
        (story.chapter(2), Some(on_chapter), &parent),
        (story.chapter(1), Some(on_story), &parent),
        (story.whole(), Some(on_chapter), &parent),
        (story.chapter(1), Some(of_other), &parent),
        (story.chapter(1), Some(hidden), &parent),
        (story.chapter(1), Some(gone), &parent),
    ];
    for (place, parent, fields) in bad {
        let body = place.body(parent, "sai chỗ");
        let answer = world
            .refused(Some(&binh), POST, Some(&body), (422, "comment.bad_place"))
            .await;
        assert_eq!(answer.fields, *fields, "{body}");
    }
    let unknown = story.chapter(1).body(Some(CommentId::new()), "sai chỗ");
    let answer = world
        .refused(
            Some(&binh),
            POST,
            Some(&unknown),
            (422, "comment.bad_place"),
        )
        .await;
    assert_eq!(answer.fields, parent);
    let mut alone = story.whole().body(None, "đoạn không có chương");
    alone["paragraphId"] = json!("p1");
    let answer = world
        .refused(Some(&binh), POST, Some(&alone), (422, "comment.bad_place"))
        .await;
    assert_eq!(answer.fields, json!({"chapterId": "required"}));

    // Under a comment whose paragraph is gone the talk may not go on either, but the comment
    // itself stays where it was.
    let answer = old_reply(&world, &binh, removed, old).await;
    assert_eq!(answer.fields, paragraph);
    assert_eq!(world.state(old).await, "visible -");
}

async fn old_reply(world: &World, who: &Person, place: Place, parent: CommentId) -> Answer {
    let body = place.body(Some(parent), "trả lời đoạn cũ");
    world
        .refused(Some(who), POST, Some(&body), (422, "comment.bad_place"))
        .await
}

/// What readers cannot see takes no comment, and answers like something that never existed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hidden_places_take_none() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let chapters = ["published", "draft", "hidden", "scheduled", "deleted"];
    let story = world.story(&chi, "kiem", "approved", &chapters).await;
    let other = world.story(&chi, "khac", "approved", &["published"]).await;
    let text = "có ai ở đây không";

    let nowhere = Place {
        chapter: Some(kernel::ChapterId::new()),
        ..story.whole()
    };
    let code = (404, "catalog.chapter_not_found");
    let body = nowhere.body(None, text);
    let unknown = world.refused(Some(&binh), POST, Some(&body), code).await;
    // A chapter of another story is as unknown as one that does not exist.
    let foreign = Place {
        chapter: Some(other.chapters[0]),
        ..story.whole()
    };
    let mut closed: Vec<Place> = (2..=5).map(|number| story.chapter(number)).collect();
    closed.extend([foreign, story.paragraph(3, "p1")]);
    for place in closed {
        // Also for the author, who knows that it is there.
        for who in [&binh, &chi] {
            let body = place.body(None, text);
            let answer = world.refused(Some(who), POST, Some(&body), code).await;
            assert_eq!(answer.text, unknown.text, "{place:?}");
        }
    }

    let code = (404, "catalog.story_not_found");
    let nowhere = Place {
        story: StoryId::new(),
        chapter: None,
        paragraph: None,
    };
    let body = nowhere.body(None, text);
    let unknown = world.refused(Some(&binh), POST, Some(&body), code).await;
    for state in ["draft", "pending_review", "rejected", "hidden", "deleted"] {
        let slug = state.replace('_', "-");
        let story = world.story(&chi, &slug, state, &["published"]).await;
        for place in [story.whole(), story.chapter(1), story.paragraph(1, "p1")] {
            let body = place.body(None, text);
            let answer = world.refused(Some(&binh), POST, Some(&body), code).await;
            assert_eq!(answer.text, unknown.text, "{place:?}");
        }
    }
    let empty = world
        .story(&chi, "chua-co-chuong", "approved", &["draft"])
        .await;
    let body = empty.whole().body(None, text);
    world.refused(Some(&binh), POST, Some(&body), code).await;

    // The same words are welcome where readers are.
    world.write(&binh, story.chapter(1), None, text).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replies_have_one_level() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let root = world.write(&binh, here, None, "gốc").await;
    let first = world.write(&mai, here, Some(root), "trả lời").await;
    let second = world
        .write(&binh, here, Some(first), "trả lời của trả lời")
        .await;
    let third = world.write(&mai, here, Some(second), "và nữa").await;
    for reply in [first, second, third] {
        assert_eq!(row(&world, reply).await["parent_id"], json!(root));
        assert_eq!(row(&world, reply).await["reply_count"], json!(0));
    }
    assert_eq!(row(&world, root).await["reply_count"], json!(3));

    // The first comment is only a shell now. Whoever answers a visible reply still can.
    world.act(Some(&ha), "hide", root).await.must_be(204, "");
    let fourth = world.write(&binh, here, Some(third), "vẫn nói tiếp").await;
    assert_eq!(row(&world, fourth).await["parent_id"], json!(root));
    assert_eq!(row(&world, root).await["reply_count"], json!(4));
    world.counters_are_right("replies").await;
}

/// The owner of the story gets the badge, by the server and not by what was sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn badge_first_vote_and_event() {
    let world = World::new().await;
    let (chi, dung) = (world.author("chi").await, world.author("dung").await);
    let binh = world.reader("binh").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let second = world.story(&chi, "hai", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");

    for extra in ["isAuthorReply", "authorId", "state", "isSpoiler"] {
        let mut body = here.body(None, "tôi là tác giả");
        body[extra] = json!(true);
        let before = world.everything().await;
        let answer = world.post(&binh, &body).await;
        assert!(
            (400..500).contains(&answer.status),
            "{extra}: {}",
            answer.text
        );
        assert_eq!(world.everything().await, before, "{extra}");
    }

    let mut wanted = Vec::new();
    let mut root = None;
    for (who, place, parent, badge, first) in [
        (&binh, here, None, false, true),
        (&binh, story.whole(), None, false, false),
        (&dung, here, None, false, true),
        (&chi, here, None, true, true),
        (&binh, second.chapter(1), None, false, true),
        (&chi, here, Some(()), true, false),
    ] {
        world.later(MINUTE);
        let parent = parent.and(root);
        let text = format!("số {}", wanted.len());
        let answer = world.post(who, &place.body(parent, &text)).await;
        let id = answer.must_be(201, "").id();
        root = root.or(Some(id));
        assert_eq!(answer.body["isAuthorReply"], json!(badge), "{text}");
        assert_eq!(answer.body["author"], who.named(), "{text}");
        wanted.push(json!({
            "event": "community.comment_created.v1", "commentId": id, "storyId": place.story,
            "chapterId": place.chapter, "paragraphId": place.paragraph, "parentId": parent,
            "authorId": who.id, "isAuthorReply": badge, "first": first,
        }));
    }
    assert_eq!(world.events().await, wanted);

    // The first vote stays used, also when the comment is gone.
    let first = root.unwrap();
    world
        .act(Some(&binh), "delete", first)
        .await
        .must_be(204, "");
    world.write(&binh, here, None, "lại từ đầu").await;
    assert_eq!(world.events().await.last().unwrap()["first"], json!(false));

    // The author has left: their story stays, but no new row names them.
    world.close_account(&chi).await;
    let late = world.write(&binh, here, None, "tác giả đâu rồi").await;
    let row = row(&world, late).await;
    assert_eq!(row["story_author_id"], json!(null));
    assert_eq!(row["is_author_reply"], json!(false));
}

/// The text as it is stored, or the word for the field `body`.
type Written<'a> = Result<&'a str, &'a str>;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn text_is_cleaned_or_refused() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");

    let longest = "ế".repeat(2_000);
    // "e" with two marks: three characters, one after NFC.
    let decomposed = "e\u{302}\u{301}".repeat(2_000);
    let too_long = "ế".repeat(2_001);
    let emoji = "🐉".repeat(2_000);
    let dragons = "🐉".repeat(2_001);
    let breaks = format!("{}\n\n\n\n\nb", "a".repeat(1_997));
    let counted = format!("{}\n\nb", "a".repeat(1_997));
    let breaks_too_long = format!("{}\n\n\n\n\nb", "a".repeat(1_998));
    let html = "<script>alert(1)</script> &amp; <b onclick=\"x\">Kiếm</b> 'và' \\ \"";
    let link = "https://lua.example/a?b=1&c=2 www.lua.example [x](javascript:alert(1))";
    let mut cases: Vec<(String, Written)> = vec![
        (String::new(), Err("required")),
        (" \n\r\n\u{a0}\u{3000} ".to_owned(), Err("required")),
        ("\u{200D}".to_owned(), Err("required")),
        (" \u{200D}\n\u{200D}\u{FE0F} ".to_owned(), Err("required")),
        ("a".to_owned(), Ok("a")),
        ("  \n a \n ".to_owned(), Ok("a")),
        (longest.clone(), Ok(longest.as_str())),
        (decomposed, Ok(longest.as_str())),
        (format!("\n  {longest}  \n"), Ok(longest.as_str())),
        (too_long, Err("too_long")),
        (emoji.clone(), Ok(emoji.as_str())),
        (dragons, Err("too_long")),
        // At most one empty line, and the length counts after that.
        ("a\nb".to_owned(), Ok("a\nb")),
        ("a\n\nb".to_owned(), Ok("a\n\nb")),
        (
            "a\n\n\nb\r\n\r\n\r\n\r\nc\r\rd".to_owned(),
            Ok("a\n\nb\n\nc\n\nd"),
        ),
        ("a\n \n \u{a0} \nb".to_owned(), Ok("a\n\nb")),
        ("a  b\n  c".to_owned(), Ok("a  b\n  c")),
        (breaks, Ok(counted.as_str())),
        (breaks_too_long, Err("too_long")),
        // Text stays text, character by character.
        (html.to_owned(), Ok(html)),
        (link.to_owned(), Ok(link)),
        (
            "👨\u{200D}👩\u{200D}👧 ❤\u{FE0F}".to_owned(),
            Ok("👨\u{200D}👩\u{200D}👧 ❤\u{FE0F}"),
        ),
        (
            "x\u{330}\u{331}\u{332}b".to_owned(),
            Ok("x\u{330}\u{331}\u{332}b"),
        ),
        (
            "x\u{330}\u{331}\u{332}\u{333}b".to_owned(),
            Err("not_allowed"),
        ),
    ];
    let hostile = [
        // Direction: a text that reads in another order than it is written.
        '\u{61C}',
        '\u{200E}',
        '\u{200F}',
        '\u{202A}',
        '\u{202E}',
        '\u{2066}',
        '\u{2069}',
        // Nothing to see: words that hide something, or look like other words.
        '\u{AD}',
        '\u{34F}',
        '\u{115F}',
        '\u{180E}',
        '\u{200B}',
        '\u{200C}',
        '\u{2028}',
        '\u{2029}',
        '\u{2060}',
        '\u{3164}',
        '\u{FEFF}',
        '\u{FFA0}',
        '\u{FFF9}',
        '\u{E0041}',
        // Control characters and characters without a meaning.
        '\0',
        '\t',
        '\u{1B}',
        '\u{7F}',
        '\u{85}',
        '\u{E000}',
        '\u{FFFF}',
    ];
    for c in hostile {
        cases.push((format!("Kiếm{c}Tôn"), Err("not_allowed")));
    }
    // What is not allowed counts first, also when the text is too long.
    cases.push((format!("{longest}\u{202E}"), Err("not_allowed")));

    let old = world.write(&binh, here, None, "trước khi sửa").await;
    let patch = format!("/comments/{old}");
    for (sent, wanted) in &cases {
        let short: String = sent.chars().take(30).collect();
        world.later(MINUTE);
        let body = here.body(None, sent);
        match wanted {
            Ok(stored) => {
                let answer = world.post(&binh, &body).await;
                let id = answer.must_be(201, "").id();
                assert_eq!(answer.body["body"], json!(stored), "{short:?}");
                assert_eq!(row(&world, id).await["body"], json!(stored), "{short:?}");
                // Gone again, so that the same text is no repeat.
                world.act(Some(&binh), "delete", id).await.must_be(204, "");

                let fresh = world
                    .write(&binh, here, None, &format!("sửa {short}"))
                    .await;
                let answer = world.patch(&binh, fresh, sent).await;
                answer.must_be(200, "");
                assert_eq!(answer.body["body"], json!(stored), "{short:?}");
                assert_eq!(row(&world, fresh).await["body"], json!(stored), "{short:?}");
                world
                    .act(Some(&binh), "delete", fresh)
                    .await
                    .must_be(204, "");
            }
            Err(word) => {
                let code = (422, "comment.bad_text");
                let answer = world.refused(Some(&binh), POST, Some(&body), code).await;
                assert_eq!(answer.fields, json!({"body": word}), "{short:?}");
                let (path, body) = (("PATCH", patch.as_str()), json!({"body": sent}));
                // Within the 15 minutes, whatever the number of cases.
                world.written_now(old).await;
                let answer = world.refused(Some(&binh), path, Some(&body), code).await;
                assert_eq!(answer.fields, json!({"body": word}), "{short:?}");
            }
        }
        // Sixty an hour is another test.
        world.later(4 * MINUTE);
    }
}

/// Puts comments of this person into the past, this long ago each. They say nothing twice.
async fn wrote_before(world: &World, who: &Person, place: Place, ago: &[Duration]) {
    for past in ago {
        sqlx::query(
            "insert into community.comments (id, story_id, chapter_id, user_id, body, created_at)
             values ($1, $2, $3, $4, 'cũ ' || $1::uuid::text, $5)",
        )
        .bind(CommentId::new())
        .bind(place.story)
        .bind(place.chapter)
        .bind(who.id)
        .bind(world.now() - *past)
        .execute(&mut *world.conn().await)
        .await
        .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limits_by_the_clock() {
    let world = World::new().await;
    let chi = world.author("chi").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.chapter(1);
    let day = 24 * HOUR;
    let seconds = |list: &[u64]| -> Vec<Duration> { list.iter().map(|s| *s * SECOND).collect() };
    let spread = |from: u64, count: u64| -> Vec<Duration> {
        (0..count).map(|n| (from + n * 20) * SECOND).collect()
    };
    let with = |mut list: Vec<Duration>, more: Duration| {
        list.push(more);
        list
    };
    // The age of the account, when the older comments were written, and how long to wait.
    let cases: Vec<(&str, Duration, Vec<Duration>, Option<u64>)> = vec![
        (
            "four in this minute",
            30 * day,
            seconds(&[1, 2, 3, 4]),
            None,
        ),
        (
            "five in this minute",
            30 * day,
            seconds(&[1, 2, 3, 4, 50]),
            Some(10),
        ),
        (
            "the fifth a moment before its minute ends",
            30 * day,
            with(seconds(&[1, 2, 3, 4]), MINUTE - MICRO),
            Some(1),
        ),
        (
            "the fifth exactly a minute ago",
            30 * day,
            with(seconds(&[1, 2, 3, 4]), MINUTE),
            None,
        ),
        ("59 in this hour", 30 * day, spread(61, 59), None),
        (
            "60 in this hour, the oldest a moment before its hour ends",
            30 * day,
            with(spread(61, 59), HOUR - MICRO),
            Some(1),
        ),
        (
            "60, the oldest exactly an hour ago",
            30 * day,
            with(spread(61, 59), HOUR),
            None,
        ),
        // Both are full: the longer wait.
        (
            "minute and hour",
            30 * day,
            with(
                [seconds(&[1, 2, 3, 4, 5]), spread(61, 54)].concat(),
                HOUR - 600 * SECOND,
            ),
            Some(600),
        ),
        (
            "a new account, four in this hour",
            day - MICRO,
            seconds(&[70, 80, 90, 100]),
            None,
        ),
        (
            "a new account, five in this hour",
            2 * HOUR,
            seconds(&[70, 80, 90, 100, 3_000]),
            Some(600),
        ),
        // It is no new account any more before the oldest comment is an hour old.
        (
            "nearly a day old, five in this hour",
            day - MICRO,
            seconds(&[70, 80, 90, 100, 3_000]),
            Some(1),
        ),
        (
            "a new account, the fifth exactly an hour ago",
            day - MICRO,
            with(seconds(&[70, 80, 90, 100]), HOUR),
            None,
        ),
        ("a day old", day, seconds(&[70, 80, 90, 100, 3_000]), None),
    ];
    for (number, (name, age, before, wait)) in cases.iter().enumerate() {
        let who = world.reader(&format!("reader{number}")).await;
        world.joined(&who, *age).await;
        wrote_before(&world, &who, here, before).await;
        let body = here.body(None, "thêm một");
        match wait {
            None => {
                world.post(&who, &body).await.must_be(201, "");
            }
            Some(seconds) => {
                let code = (429, "request.rate_limited");
                let answer = world.refused(Some(&who), POST, Some(&body), code).await;
                assert_eq!(answer.retry_after, Some(seconds.to_string()), "{name}");
            }
        }
    }

    // A deleted comment still counts, a refused request does not.
    let binh = world.reader("binh").await;
    for number in 0..5 {
        let body = here.body(None, &format!("nhanh {number}"));
        world
            .refused(
                Some(&binh),
                POST,
                Some(&here.body(None, "")),
                (422, "comment.bad_text"),
            )
            .await;
        let id = world.post(&binh, &body).await.must_be(201, "").id();
        world.act(Some(&binh), "delete", id).await.must_be(204, "");
    }
    let body = here.body(None, "nhanh quá");
    world
        .refused(
            Some(&binh),
            POST,
            Some(&body),
            (429, "request.rate_limited"),
        )
        .await;
    // Too much at once is said before "the same text".
    let mai = world.reader("mai").await;
    for number in 0..5 {
        let body = here.body(None, &format!("mai {number}"));
        world.post(&mai, &body).await.must_be(201, "");
    }
    let body = here.body(None, "mai 0");
    world
        .refused(Some(&mai), POST, Some(&body), (429, "request.rate_limited"))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_text_once_in_ten_minutes() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let mai = world.reader("mai").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let other = world.story(&chi, "khac", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let first = world.write(&binh, here, None, "Kiếm hay quá").await;

    let refused = (409, "comment.duplicate");
    for place in [here, story.whole(), other.chapter(1)] {
        for same in ["Kiếm hay quá", "  Kie\u{302}\u{301}m hay quá\n"] {
            let body = place.body(None, same);
            world.refused(Some(&binh), POST, Some(&body), refused).await;
        }
    }
    let same = here.body(None, "Kiếm hay quá");
    world.post(&mai, &same).await.must_be(201, "");
    world
        .post(&binh, &here.body(None, "kiếm hay quá"))
        .await
        .must_be(201, "");

    // Hidden is no way out, and the ten minutes end exactly.
    world.act(Some(&chi), "hide", first).await.must_be(204, "");
    world.later(10 * MINUTE - MICRO);
    world.refused(Some(&binh), POST, Some(&same), refused).await;
    world.later(MICRO);
    let second = world.post(&binh, &same).await.must_be(201, "").id();

    // Who takes a comment back may write it again.
    world.refused(Some(&binh), POST, Some(&same), refused).await;
    world
        .act(Some(&binh), "delete", second)
        .await
        .must_be(204, "");
    world.post(&binh, &same).await.must_be(201, "");
    let rows = "select count(*) from community.comments";
    assert_eq!(world.number(rows).await, 5, "what was refused left nothing");
}

/// Eight requests of one person stand at the same row before the first one has ended, so
/// whoever counts without a lock lets all of them in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limits_hold_in_parallel() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let (lan, mai) = (world.reader("lan").await, world.reader("mai").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    world.write(&mai, here, None, "đã có").await;
    let texts = |who: &Person| -> Vec<String> {
        let same = who.id == lan.id;
        let text = |number: usize| match same {
            true => "như nhau".to_owned(),
            false => format!("số {number}"),
        };
        (0..8).map(text).collect()
    };
    for (who, refused, accepted) in [
        (&binh, (429, "request.rate_limited"), 5),
        (&lan, (409, "comment.duplicate"), 1),
    ] {
        let held = world.hold_count(here).await;
        let tasks: Vec<_> = texts(who)
            .iter()
            .map(|text| world.start(who, "POST", "/comments", Some(&here.body(None, text))))
            .collect();
        world
            .blocked(8, || tasks.iter().all(|task| task.is_finished()))
            .await;
        held.commit().await.unwrap();
        let mut seen = 0;
        for task in tasks {
            let answer = end(task).await;
            if answer.status == 201 {
                seen += 1;
            } else {
                answer.must_be(refused.0, refused.1);
            }
        }
        assert_eq!(seen, accepted, "{}", who.handle);
        // Only one of them was the first comment on the story.
        let first = world.events().await;
        let first = first
            .iter()
            .filter(|e| e["authorId"] == json!(who.id) && e["first"] == json!(true));
        assert_eq!(first.count(), 1, "{}", who.handle);
        world.counters_are_right("eight at once").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_key_once() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let mai = world.reader("mai").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let body = here.body(None, "zzkhuất một lần");
    let first = world.post_with_key(&binh, &body, "key-1").await;
    first.must_be(201, "");
    let after = world.everything().await;
    for _ in 0..2 {
        let again = world.post_with_key(&binh, &body, "key-1").await;
        again.must_be(201, "");
        assert_eq!(again.body, first.body);
    }
    assert_eq!(world.everything().await, after);
    let another = here.body(None, "thân khác");
    let answer = world.post_with_key(&binh, &another, "key-1").await;
    answer.must_be(422, "request.idempotency_mismatch");
    let answer = world.post_with_key(&binh, &another, "a b").await;
    answer.must_be(422, "request.idempotency_key_invalid");
    assert_eq!(world.everything().await, after);
    // The key belongs to the person.
    let other = world.post_with_key(&mai, &body, "key-1").await;
    assert_ne!(other.must_be(201, "").id(), first.id());

    // The key must not keep the text for a day, and not give it back when it is hidden.
    let kept = "select count(*) from platform.idempotency_keys k where k::text like '%zzkhu%'";
    assert_eq!(world.number(kept).await, 0);
    world
        .act(Some(&chi), "hide", first.id())
        .await
        .must_be(204, "");
    let again = world.post_with_key(&binh, &body, "key-1").await;
    assert_eq!(again.must_be(201, "").id(), first.id());
    assert_eq!(again.body["state"], json!("hidden"));
    assert_eq!(again.body["body"], json!(null));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn edit_within_fifteen_minutes() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let id = world.write(&binh, here, None, "lần một").await;
    let wrote = world.now();
    let events = world.events().await;
    let path = format!("/comments/{id}");
    let path = ("PATCH", path.as_str());
    let text = json!({"body": "lần hai"});

    // Only the writer, whatever else somebody may do.
    for who in [&mai, &chi, &ha] {
        world
            .refused(Some(who), path, Some(&text), (403, "auth.forbidden"))
            .await;
    }
    world
        .refused(None, path, Some(&text), (401, "auth.required"))
        .await;

    // The same text is no edit.
    let same = world.patch(&binh, id, " lần một ").await;
    same.must_be(200, "");
    assert_eq!(same.body["edited"], json!(false));
    assert_eq!(row(&world, id).await["edited_at"], json!(null));

    world.later(15 * MINUTE - MICRO);
    let answer = world.patch(&binh, id, "lần hai").await;
    answer.must_be(200, "");
    assert_eq!(answer.id(), id);
    assert_eq!(answer.body["body"], json!("lần hai"));
    assert_eq!(answer.body["edited"], json!(true));
    let times: (time::OffsetDateTime, time::OffsetDateTime) =
        sqlx::query_as("select created_at, edited_at from community.comments where id = $1")
            .bind(id)
            .fetch_one(&mut *world.conn().await)
            .await
            .unwrap();
    assert_eq!(times, (wrote, world.now()));
    world.later(MICRO);
    let late = json!({"body": "lần ba"});
    let expired = (409, "comment.edit_expired");
    world.refused(Some(&binh), path, Some(&late), expired).await;
    assert_eq!(world.events().await, events, "an edit is no event");

    // Hidden: the writer may not change what is being judged. Deleted or unknown: no comment.
    let second = world.write(&binh, here, None, "bị ẩn").await;
    world.act(Some(&chi), "hide", second).await.must_be(204, "");
    let address = format!("/comments/{second}");
    let path = ("PATCH", address.as_str());
    world
        .refused(Some(&binh), path, Some(&text), (409, "comment.hidden"))
        .await;
    world
        .act(Some(&binh), "delete", second)
        .await
        .must_be(204, "");
    let missing = (404, "comment.not_found");
    world.refused(Some(&binh), path, Some(&text), missing).await;
    let address = format!("/comments/{}", CommentId::new());
    world
        .refused(Some(&binh), ("PATCH", &address), Some(&text), missing)
        .await;
    let more = json!({"body": "x", "isAuthorReply": true});
    let third = world.write(&binh, here, None, "ba").await;
    let address = format!("/comments/{third}");
    let answer = world.ask(Some(&binh), "PATCH", &address, Some(&more)).await;
    assert!((400..500).contains(&answer.status));
    assert_eq!(row(&world, third).await["body"], json!("ba"));
    world.counters_are_right("edits").await;
}

/// A comment in a place that readers can no longer see.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn own_comments_in_a_hidden_place() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let chapters = ["published", "published"];
    let story = world.story(&chi, "kiem", "approved", &chapters).await;
    let here = story.chapter(2);
    let mut ids = Vec::new();
    for number in 0..3 {
        ids.push(
            world
                .write(&binh, here, None, &format!("số {number}"))
                .await,
        );
    }
    world
        .run(&format!(
            "update catalog.chapters set state = 'hidden' where id = '{}'",
            story.chapters[1]
        ))
        .await;
    let (address, text) = (format!("/comments/{}", ids[0]), json!({"body": "sửa"}));
    let missing = (404, "comment.not_found");
    // Nobody can see or change it, and a stranger does not learn that it is there.
    let patch = ("PATCH", address.as_str());
    for who in [&binh, &mai] {
        world.refused(Some(who), patch, Some(&text), missing).await;
    }
    let (hide, restore) = (format!("{address}/hide"), format!("{address}/restore"));
    let reason = json!({"reason": "spam"});
    for (method, path) in [("DELETE", &address), ("POST", &hide), ("POST", &restore)] {
        let body = (method == "POST").then_some(&reason);
        world
            .refused(Some(&mai), (method, path), body, missing)
            .await;
    }
    // But the writer may always take it back, and who keeps order still can.
    world
        .act(Some(&binh), "delete", ids[0])
        .await
        .must_be(204, "");
    world.act(Some(&chi), "hide", ids[1]).await.must_be(204, "");
    world.act(Some(&ha), "hide", ids[2]).await.must_be(204, "");
    assert_eq!(world.state(ids[0]).await, "deleted -");
    assert_eq!(world.state(ids[1]).await, "hidden author");
    assert_eq!(world.state(ids[2]).await, "hidden staff");
    world.counters_are_right("in a hidden chapter").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_keeps_replies() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let mai = world.reader("mai").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let root = world.write(&binh, here, None, "zzkhuất gốc").await;
    let reply = world.write(&mai, here, Some(root), "ở lại").await;
    let alone = world.write(&binh, here, None, "zzkhuất một mình").await;
    for id in [root, alone] {
        world.act(Some(&binh), "delete", id).await.must_be(204, "");
        let gone = json!({
            "event": "community.comment_visibility.v1", "commentId": id, "storyId": story.id,
            "chapterId": here.chapter, "paragraphId": "p1", "visible": false,
        });
        assert_eq!(world.events().await.last(), Some(&gone));
        // Again: the same answer, and nothing happens.
        let after = world.everything().await;
        world.act(Some(&binh), "delete", id).await.must_be(204, "");
        assert_eq!(world.everything().await, after);
    }
    // The text is gone from the table, not only from the page.
    let found = "select count(*) from community.comments where body like '%zzkhu%'";
    assert_eq!(world.number(found).await, 0);
    assert_eq!(world.state(reply).await, "visible -");
    assert_eq!(row(&world, reply).await["parent_id"], json!(root));
    world.counters_are_right("deleted").await;

    let list = format!("/chapters/{}/comments", story.chapters[0]);
    let page = world.get(&list).await;
    assert_eq!(
        page.ids(),
        [root],
        "a shell for the reply, nothing for the other"
    );
    // The last reply goes, and the shell with it.
    world
        .act(Some(&mai), "delete", reply)
        .await
        .must_be(204, "");
    assert!(world.get(&list).await.ids().is_empty());
    // The counting still knows who wrote, until the person leaves.
    let refs = comment_refs(&mut *world.conn().await, &[root])
        .await
        .unwrap();
    assert!(refs.iter().all(|r| r.author.is_none() && r.body.is_none()));
    let address = format!("/comments/{}", CommentId::new());
    let missing = (404, "comment.not_found");
    world
        .refused(Some(&binh), ("DELETE", &address), None, missing)
        .await;
}

/// Who may write at all, and what is asked first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_may_write() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let body = story.whole().body(None, "xin chào");
    world
        .refused(None, POST, Some(&body), (401, "auth.required"))
        .await;
    let unverified = binh.clone().unverified();
    world
        .refused(
            Some(&unverified),
            POST,
            Some(&body),
            (403, "auth.verify_email"),
        )
        .await;
    let without = binh.clone().without(Capability::CommentCreate);
    world
        .refused(Some(&without), POST, Some(&body), (403, "auth.forbidden"))
        .await;
    let address = format!("/comments/{}", CommentId::new());
    world
        .refused(None, ("DELETE", &address), None, (401, "auth.required"))
        .await;

    // The text before the place, the place before the limits.
    let nowhere = Place {
        story: StoryId::new(),
        ..story.whole()
    };
    let bad = nowhere.body(None, "");
    world
        .refused(Some(&binh), POST, Some(&bad), (422, "comment.bad_text"))
        .await;
    for number in 0..5 {
        let body = story.whole().body(None, &format!("số {number}"));
        world.post(&binh, &body).await.must_be(201, "");
    }
    let bad = nowhere.body(None, "xin chào");
    world
        .refused(
            Some(&binh),
            POST,
            Some(&bad),
            (404, "catalog.story_not_found"),
        )
        .await;
    world
        .refused(
            Some(&binh),
            POST,
            Some(&body),
            (429, "request.rate_limited"),
        )
        .await;

    // The whole answer, once. The list shows the same.
    world.later(MINUTE);
    let answer = world.post(&binh, &body).await;
    let wanted = json!({
        "id": answer.must_be(201, "").id(), "state": "visible", "author": binh.named(),
        "isAuthorReply": false, "body": "xin chào", "createdAt": "2027-01-15T10:01:00Z",
        "edited": false, "paragraphId": null, "chapterNumber": null, "replyCount": 0,
        "replies": [],
    });
    assert_eq!(answer.body, wanted);
}

/// The switch of an admin, and the two numbers that an admin can change. The values live as
/// long as the process, so they are put back whatever happens.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn flag_and_settings() {
    let world = std::sync::Arc::new(World::alone().await);
    let test = {
        let world = world.clone();
        tokio::spawn(async move { flag_and_settings_of(&world).await })
    };
    let result = test.await;
    let mut conn = world.conn().await;
    set_flag(&mut conn, Flag::Comments, true, None)
        .await
        .unwrap();
    for key in [
        SettingKey::LimitsCommentCharsMax,
        SettingKey::LimitsNewAccountCommentsPerHour,
    ] {
        set_setting(&mut conn, key, &key.default_value(), None)
            .await
            .unwrap();
    }
    assert!(result.is_ok(), "see the panic above");
}

async fn flag_and_settings_of(world: &World) {
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let binh = world.reader("binh").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.chapter(1);
    let first = world.write(&binh, here, None, "một").await;
    let second = world.write(&binh, here, None, "hai").await;
    let mut conn = world.conn().await;

    set_flag(&mut conn, Flag::Comments, false, None)
        .await
        .unwrap();
    let closed = (403, "comment.closed");
    world.later(MINUTE);
    // Also for staff, and before the text is looked at.
    for (who, text) in [(&binh, "ba"), (&binh, ""), (&ha, "ba")] {
        world
            .refused(Some(who), POST, Some(&here.body(None, text)), closed)
            .await;
    }
    let address = format!("/comments/{first}");
    let text = json!({"body": "sửa"});
    world
        .refused(Some(&binh), ("PATCH", &address), Some(&text), closed)
        .await;
    // Reading and keeping order go on.
    world
        .act(Some(&binh), "delete", first)
        .await
        .must_be(204, "");
    world.act(Some(&chi), "hide", second).await.must_be(204, "");
    world
        .act(Some(&chi), "restore", second)
        .await
        .must_be(204, "");
    let list = format!("/chapters/{}/comments", story.chapters[0]);
    assert_eq!(world.get(&list).await.ids(), [second]);
    set_flag(&mut conn, Flag::Comments, true, None)
        .await
        .unwrap();

    let key = SettingKey::LimitsCommentCharsMax;
    set_setting(&mut conn, key, &json!(3), None).await.unwrap();
    world.write(&binh, here, None, "bốn").await;
    world.later(MINUTE);
    let bad = (422, "comment.bad_text");
    let long = here.body(None, "dài.");
    let answer = world.refused(Some(&binh), POST, Some(&long), bad).await;
    assert_eq!(answer.fields, json!({"body": "too_long"}));

    let key = SettingKey::LimitsNewAccountCommentsPerHour;
    set_setting(&mut conn, key, &json!(2), None).await.unwrap();
    let mai = world.reader("mai").await;
    world.joined(&mai, HOUR).await;
    world.write(&mai, here, None, "a").await;
    world.write(&mai, here, None, "b").await;
    world.later(MINUTE);
    let more = here.body(None, "c");
    world
        .refused(Some(&mai), POST, Some(&more), (429, "request.rate_limited"))
        .await;
    // With 0 nobody new may write, and there is no moment to come back in this hour.
    set_setting(&mut conn, key, &json!(0), None).await.unwrap();
    let lan = world.reader("lan").await;
    world.joined(&lan, HOUR).await;
    let answer = world
        .refused(Some(&lan), POST, Some(&more), (429, "request.rate_limited"))
        .await;
    assert_eq!(
        answer.retry_after.as_deref(),
        Some("82800"),
        "until it is a day old"
    );
    world.write(&binh, here, None, "năm").await;
}
