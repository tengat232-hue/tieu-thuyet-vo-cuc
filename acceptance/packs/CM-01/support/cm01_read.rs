//! Reading comments and their numbers.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::BTreeMap;

use community::api::{CommentState, comment_for_case, comment_refs};
use kernel::{ChapterId, CommentId};
use serde_json::{Value, json};

use crate::support::{MINUTE, Person, Place, SECOND, Statements, Story, World};

const SECRET: &str = "zzkhuất";
const SHARED_30: &str = "public, s-maxage=30";

fn routes(story: &Story, chapter: usize, root: CommentId) -> Vec<String> {
    let chapter = story.chapters[chapter - 1];
    vec![
        format!("/stories/{}/comments", story.slug),
        format!("/stories/{}/comments?sort=top", story.slug),
        format!("/chapters/{chapter}/comments"),
        format!("/chapters/{chapter}/comments?sort=top"),
        format!("/chapters/{chapter}/comments?paragraphId=p1"),
        format!("/chapters/{chapter}/comment-counts"),
        format!("/comments/{root}/replies"),
    ]
}

/// A shell shows that something was here, and nothing else.
fn shell(item: &Value) {
    for (field, wanted) in [
        ("author", json!(null)),
        ("body", json!(null)),
        ("isAuthorReply", json!(false)),
        ("edited", json!(false)),
    ] {
        assert_eq!(item[field], wanted, "{item}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hidden_text_never_leaves() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let lan = world.reader("lan").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let mut hidden = Vec::new();
    let mut shells = Vec::new();
    for place in [story.whole(), story.chapter(1), story.paragraph(1, "p1")] {
        for how in ["author", "staff", "deleted", "left", "replies"] {
            for replied in [true, false] {
                let who = match how {
                    "left" => &lan,
                    // The badge must not say who wrote a shell.
                    "author" => &chi,
                    _ => &binh,
                };
                let text = format!("{SECRET} {how} {replied} {}", hidden.len());
                let id = world.write(who, place, None, &text).await;
                // Edited, so that "edited" could tell something.
                world
                    .patch(who, id, &format!("{text}!"))
                    .await
                    .must_be(200, "");
                if replied {
                    let text = format!("đáp {id}");
                    world.write(&mai, place, Some(id), &text).await;
                }
                let text = format!("{SECRET} trả lời {id}");
                let reply = world.write(&binh, place, Some(id), &text).await;
                // The reply goes in every case, the comment itself in all but one.
                world.act(Some(&chi), "hide", reply).await.must_be(204, "");
                hidden.push(reply);
                let act = match how {
                    "author" => Some((&chi, "hide")),
                    "staff" => Some((&ha, "hide")),
                    "deleted" => Some((&binh, "delete")),
                    _ => None,
                };
                if let Some((who, action)) = act {
                    world.act(Some(who), action, id).await.must_be(204, "");
                }
                if how == "replies" {
                    world
                        .patch(&binh, id, &format!("rõ {id}"))
                        .await
                        .must_be(200, "");
                    continue;
                }
                hidden.push(id);
                if replied {
                    shells.push((place, id, how));
                }
                // Sixty an hour is another test.
                world.later(4 * MINUTE);
            }
        }
    }
    world.close_account(&lan).await;
    crate::support::end(world.start_forget(&lan)).await;

    let root = shells[0].1;
    let mut paths = routes(&story, 1, root);
    for (_, id, _) in &shells {
        paths.push(format!("/comments/{id}/replies"));
    }
    let inbox = format!("/studio/comments?storyId={}&limit=50", story.id);
    let seen_by: [Option<&Person>; 5] = [None, Some(&binh), Some(&chi), Some(&ha), Some(&mai)];
    for who in seen_by {
        for path in &paths {
            let answer = world.ask(who, "GET", path, None).await;
            answer.must_be(200, "");
            assert!(!answer.text.contains(SECRET), "{path}: {}", answer.text);
        }
    }
    let answer = world.ask(Some(&chi), "GET", &inbox, None).await;
    assert!(!answer.ids().is_empty());
    assert!(!answer.text.contains(SECRET), "{}", answer.text);

    // With a visible reply a shell stays, without one nothing.
    for (place, id, how) in &shells {
        let path = match place.chapter {
            None => "/stories/kiem/comments?limit=50".to_owned(),
            Some(chapter) => format!("/chapters/{chapter}/comments?limit=50"),
        };
        let page = world.get(&path).await;
        let items = page.body["items"].as_array().unwrap();
        let item = items.iter().find(|item| item["id"] == json!(id));
        let item = item.unwrap_or_else(|| panic!("{how}: no shell"));
        shell(item);
        let state = if matches!(*how, "author" | "staff") {
            "hidden"
        } else {
            "deleted"
        };
        assert_eq!(item["state"], json!(state), "{how}");
        assert_eq!(item["replyCount"], json!(1), "{how}");
        assert_eq!(item["replies"][0]["author"], mai.named(), "{how}");
        assert_eq!(item["replies"].as_array().unwrap().len(), 1, "{how}");
        for item in items {
            let (state, replies) = (&item["state"], &item["replyCount"]);
            assert!(*state == json!("visible") || *replies != json!(0), "{item}");
        }
    }

    // Other modules: closed for everybody but the one who decides.
    let mut conn = world.conn().await;
    for id in &hidden {
        let refs = comment_refs(&mut conn, &[*id]).await.unwrap();
        for one in refs {
            assert_eq!((one.author, one.body), (None, None));
            assert_ne!(one.state, CommentState::Visible);
        }
        let case = comment_for_case(&mut conn, *id).await.unwrap();
        let Some(case) = case else { continue };
        let text = case.body.unwrap_or_default();
        assert_eq!(text.contains(SECRET), case.state == CommentState::Hidden);
    }
    world.counters_are_right("hidden texts").await;
}

/// Comments in the past, with a count of visible replies each. Written by SQL, because they
/// need chosen times. Some have the same time, and the ids are in another order.
async fn past(world: &World, who: &Person, place: Place, replies: &[usize]) -> Vec<CommentId> {
    let mut ids: Vec<CommentId> = replies.iter().map(|_| CommentId::new()).collect();
    let middle = ids.len() / 2;
    ids.swap(0, middle);
    let mut conn = world.conn().await;
    let insert = "insert into community.comments
         (id, story_id, chapter_id, paragraph_id, parent_id, user_id, story_author_id, body,
          reply_count, created_at)
         select $1, $2, $3, $4, $5, $6, author_id, $7, $8, $9 from catalog.stories where id = $2";
    for (number, (id, count)) in ids.iter().zip(replies).enumerate() {
        let hour = time::Duration::hours(5);
        let at = world.now() - hour + time::Duration::seconds(number as i64 / 3);
        for reply in 0..=*count {
            let root = reply == 0;
            sqlx::query(insert)
                .bind(if root { *id } else { CommentId::new() })
                .bind(place.story)
                .bind(place.chapter)
                .bind(place.paragraph)
                .bind((!root).then_some(*id))
                .bind(who.id)
                .bind(format!("bình luận {number}.{reply}"))
                .bind(if root {
                    i32::try_from(*count).unwrap()
                } else {
                    0
                })
                .bind(at + time::Duration::minutes(reply as i64))
                .execute(&mut *conn)
                .await
                .unwrap();
        }
    }
    crate::support::run(
        &mut conn,
        "delete from community.comment_counts;
         insert into community.comment_counts (chapter_id, paragraph_id, visible)
         select chapter_id, coalesce(paragraph_id, ''), count(*) from community.comments
         where state = 'visible' and chapter_id is not null group by 1, 2",
    )
    .await;
    ids
}

/// The order of a list, by a plain sort in the test.
async fn sorted(world: &World, place: Place, top: bool) -> Vec<CommentId> {
    let rows: Vec<(CommentId, i32, time::OffsetDateTime)> = sqlx::query_as(
        "select id, reply_count, created_at from community.comments
         where story_id = $1 and chapter_id is not distinct from $2 and parent_id is null",
    )
    .bind(place.story)
    .bind(place.chapter)
    .fetch_all(&mut *world.conn().await)
    .await
    .unwrap();
    let mut rows = rows;
    rows.sort_by_key(|(id, replies, at)| {
        let replies = if top { *replies } else { 0 };
        std::cmp::Reverse((replies, *at, id.as_uuid()))
    });
    rows.into_iter().map(|(id, _, _)| id).collect()
}

fn joined(path: &str, more: &str) -> String {
    let sign = if path.contains('?') { '&' } else { '?' };
    format!("{path}{sign}{more}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pages_while_comments_arrive() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let mai = world.reader("mai").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let counts: Vec<usize> = (0..45)
        .map(|number| [0, 3, 0, 1, 0, 0, 2][number % 7])
        .collect();
    for place in [story.whole(), story.paragraph(1, "p1")] {
        past(&world, &binh, place, &counts).await;
    }
    let chapter = story.chapters[0];
    let lists = [
        ("/stories/kiem/comments".to_owned(), story.whole()),
        (format!("/chapters/{chapter}/comments"), story.chapter(1)),
    ];
    for (path, place) in lists {
        for (sort, top) in [("", false), ("sort=new", false), ("sort=top", true)] {
            let path = if sort.is_empty() {
                path.clone()
            } else {
                joined(&path, sort)
            };
            for (limit, size) in [(None, 20), (Some(1), 1), (Some(15), 15), (Some(50), 50)] {
                let before = sorted(&world, place, top).await;
                let path = match limit {
                    Some(limit) => joined(&path, &format!("limit={limit}")),
                    None => path.clone(),
                };
                let (mut seen, mut next) = (Vec::new(), None::<String>);
                // With one on a page, a few pages are enough.
                let pages = if limit == Some(1) { 8 } else { usize::MAX };
                for _ in 0..pages {
                    let path = match &next {
                        Some(cursor) => joined(&path, &format!("cursor={cursor}")),
                        None => path.clone(),
                    };
                    let page = world.get(&path).await;
                    let ids = page.ids();
                    assert!(!ids.is_empty() && ids.len() <= size, "{path}");
                    let full = ids.len() == size;
                    seen.extend(ids);
                    next = page.next();
                    if next.is_none() {
                        break;
                    }
                    assert!(full, "{path}: only the last page may be shorter");
                    // Somebody writes while the reader turns the page.
                    if seen.len() < 30 {
                        let text = format!("{path} {}", seen.len());
                        world.write(&mai, place, None, &text).await;
                        world.later(MINUTE);
                    }
                }
                // By replies a new comment stands below those with replies, so it may still come.
                if top {
                    seen.retain(|id| before.contains(id));
                }
                let wanted = if next.is_none() {
                    before.len()
                } else {
                    seen.len()
                };
                assert_eq!(
                    seen,
                    before[..wanted],
                    "{path}: no gap, no repeat, no new one"
                );
            }
        }
    }

    // Exactly full is the last page.
    let (root, path) = {
        let here = story.paragraph(1, "p3");
        let ids = past(&world, &binh, here, &[20]).await;
        (ids[0], format!("/comments/{}/replies", ids[0]))
    };
    let all: Vec<CommentId> = sqlx::query_scalar(
        "select id from community.comments where parent_id = $1 order by created_at, id",
    )
    .bind(root)
    .fetch_all(&mut *world.conn().await)
    .await
    .unwrap();
    let page = world.get(&path).await;
    assert_eq!(page.ids(), all, "replies: oldest first");
    assert_eq!(page.next(), None);
    let first = world.get(&joined(&path, "limit=19")).await;
    assert_eq!(first.ids(), all[..19]);
    let cursor = first.next().expect("one more");
    let rest = world
        .get(&joined(&path, &format!("limit=5&cursor={cursor}")))
        .await;
    assert_eq!(rest.ids(), all[19..]);
    let missing = world
        .get(&format!("/comments/{}/replies", CommentId::new()))
        .await;
    missing.must_be(404, "comment.not_found");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parameters_are_checked() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 2])
        .await;
    let other = world.story(&chi, "khac", "approved", &["published"]).await;
    for place in [story.whole(), story.paragraph(1, "p1"), other.whole()] {
        past(&world, &binh, place, &[2; 25]).await;
    }
    let root = world.get("/stories/kiem/comments").await.ids()[0];
    let chapter = story.chapters[0];
    let lists = [
        "/stories/kiem/comments".to_owned(),
        format!("/chapters/{chapter}/comments"),
        format!("/comments/{root}/replies"),
    ];
    for path in &lists {
        for (query, fields) in [
            ("limit=0", json!({"limit": "too_small"})),
            ("limit=51", json!({"limit": "too_large"})),
            ("limit=abc", json!({"limit": "invalid"})),
            ("limit=-1", json!({"limit": "invalid"})),
            ("limit=", json!({"limit": "invalid"})),
        ] {
            let answer = world.get(&joined(path, query)).await;
            answer.must_be(422, "comment.bad_filter");
            assert_eq!(answer.fields, fields, "{path} {query}");
        }
        for cursor in ["", "x", "e30", "%00"] {
            let answer = world.get(&joined(path, &format!("cursor={cursor}"))).await;
            answer.must_be(422, "pagination.bad_cursor");
        }
    }
    for path in &lists[..2] {
        let answer = world.get(&joined(path, "sort=old&limit=0")).await;
        answer.must_be(422, "comment.bad_filter");
        assert_eq!(
            answer.fields,
            json!({"sort": "invalid", "limit": "too_small"})
        );
    }

    // A cursor belongs to its list and its order.
    let mut cursors: Vec<(String, String)> = Vec::new();
    for path in [
        "/stories/kiem/comments".to_owned(),
        "/stories/kiem/comments?sort=top".to_owned(),
        "/stories/khac/comments".to_owned(),
        format!("/chapters/{chapter}/comments"),
        format!("/chapters/{chapter}/comments?paragraphId=p1"),
        format!("/comments/{root}/replies?limit=1"),
    ] {
        let cursor = world.get(&path).await.next().expect("a second page");
        cursors.push((path, cursor));
    }
    for (of, cursor) in &cursors {
        for (path, _) in &cursors {
            let answer = world.get(&joined(path, &format!("cursor={cursor}"))).await;
            if path == of {
                answer.must_be(200, "");
            } else {
                answer.must_be(422, "pagination.bad_cursor");
            }
        }
    }
    // Another size is no other list.
    let (path, cursor) = &cursors[0];
    let answer = world
        .get(&joined(path, &format!("limit=3&cursor={cursor}")))
        .await;
    assert_eq!(answer.ids().len(), 3);
}

/// Each list, compared with what stands in the table, and the numbers compared with the lists.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn counts_equal_the_lists() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 2])
        .await;
    let chapter = story.chapters[0];
    let path = format!("/chapters/{chapter}/comment-counts");
    let empty = world.get(&path).await;
    assert_eq!(empty.body, json!({"total": 0, "paragraphs": {}}));

    let places = [
        story.chapter(1),
        story.paragraph(1, "p1"),
        story.paragraph(1, "p2"),
        story.paragraph(1, "p3"),
        // Not in the numbers of the first chapter.
        story.whole(),
        story.paragraph(2, "p1"),
    ];
    let mut wanted: BTreeMap<&str, u64> = BTreeMap::new();
    for (number, place) in places.iter().enumerate() {
        let root = world
            .write(&binh, *place, None, &format!("gốc {number}"))
            .await;
        let reply = world
            .write(&mai, *place, Some(root), &format!("đáp {number}"))
            .await;
        let gone = world
            .write(&mai, *place, None, &format!("mất {number}"))
            .await;
        world.act(Some(&ha), "hide", gone).await.must_be(204, "");
        let visible = match place.paragraph {
            // The comment is a shell, its reply still counts.
            Some("p1") => {
                world
                    .act(Some(&binh), "delete", root)
                    .await
                    .must_be(204, "");
                1
            }
            // Nothing is left: no entry with 0.
            Some("p3") => {
                for (who, id) in [(&binh, root), (&mai, reply)] {
                    world.act(Some(who), "delete", id).await.must_be(204, "");
                }
                0
            }
            _ => 2,
        };
        if place.chapter == Some(chapter) && visible > 0 {
            wanted.insert(place.paragraph.unwrap_or(""), visible);
        }
    }
    let counts = world.get(&path).await;
    counts.must_be(200, "");
    let total: u64 = wanted.values().sum();
    assert_eq!(counts.body, json!({"total": total, "paragraphs": wanted}));
    assert_eq!(counts.cache.as_deref(), Some(SHARED_30));

    let in_list = async |path: String| -> u64 {
        let page = world.get(&path).await;
        page.must_be(200, "");
        assert_eq!(page.cache.as_deref(), Some(SHARED_30), "{path}");
        let items = page.body["items"].as_array().unwrap();
        items
            .iter()
            .map(|item| {
                let visible = u64::from(item["state"] == json!("visible"));
                visible + item["replyCount"].as_u64().unwrap()
            })
            .sum()
    };
    let list = format!("/chapters/{chapter}/comments");
    assert_eq!(in_list(list.clone()).await, total, "the whole chapter");
    for paragraph in ["", "p1", "p2", "p3", "khong-co", "p1%00"] {
        let there = wanted.get(paragraph).copied().unwrap_or(0);
        let path = format!("{list}?paragraphId={paragraph}");
        assert_eq!(in_list(path).await, there, "{paragraph:?}");
    }
    assert_eq!(
        in_list("/stories/kiem/comments".to_owned()).await,
        2,
        "only on the story"
    );

    // A paragraph that the author has removed keeps its comments, in the list and the number.
    world.rewrite(chapter, &chi, &["p1", "p3"]).await;
    assert_eq!(world.get(&path).await.body, counts.body);
    assert_eq!(in_list(list).await, total);
    world.counters_are_right("lists").await;
}

/// The shape of an answer, with the same person several times on one page.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_two_replies_and_names() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let mai = world.reader("mai").await;
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 2])
        .await;
    let here = story.paragraph(2, "p2");
    let start = world.now();
    let root = world.write(&binh, here, None, "gốc <b>").await;
    let hidden = world.write(&mai, here, Some(root), "bị ẩn").await;
    let first = world.write(&chi, here, Some(root), "một").await;
    let second = world.write(&binh, here, Some(root), "hai").await;
    let third = world.write(&mai, here, Some(root), "ba").await;
    let other = world.write(&binh, here, None, "gốc khác").await;
    world.act(Some(&chi), "hide", hidden).await.must_be(204, "");
    world
        .patch(&binh, second, "hai, đã sửa")
        .await
        .must_be(200, "");

    let at = |number: u32| {
        use time::format_description::well_known::Rfc3339;
        json!((start + number * 61 * SECOND).format(&Rfc3339).unwrap())
    };
    let one = |id: CommentId, who: &Person, body: &str, written: u32| {
        json!({
            "id": id, "state": "visible", "author": who.named(), "isAuthorReply": false,
            "body": body, "createdAt": at(written), "edited": false, "paragraphId": "p2",
            "chapterNumber": 2, "replyCount": 0, "replies": [],
        })
    };
    let mut of_chi = one(first, &chi, "một", 3);
    of_chi["isAuthorReply"] = json!(true);
    let mut edited = one(second, &binh, "hai, đã sửa", 4);
    edited["edited"] = json!(true);
    let last = one(third, &mai, "ba", 5);
    let mut full = one(root, &binh, "gốc <b>", 1);
    full["replyCount"] = json!(3);
    full["replies"] = json!([of_chi, edited]);
    let page = world
        .get(&format!("/chapters/{}/comments", story.chapters[1]))
        .await;
    let wanted = json!({"items": [one(other, &binh, "gốc khác", 6), full], "nextCursor": null});
    assert_eq!(page.body, wanted);

    let replies = world.get(&format!("/comments/{root}/replies")).await;
    let wanted = json!({"items": [of_chi, edited, last], "nextCursor": null});
    assert_eq!(replies.body, wanted);
    assert_eq!(replies.cache.as_deref(), Some(SHARED_30));
    // A reply has no replies of its own.
    let none = world.get(&format!("/comments/{first}/replies")).await;
    assert!(none.ids().is_empty());
}

/// The look at the place, the comments, their first replies, the names.
#[tokio::test]
async fn at_most_four_statements() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 2])
        .await;
    let few = world.story(&chi, "it", "approved", &["published"]).await;
    for place in [story.whole(), story.paragraph(1, "p1")] {
        past(&world, &binh, place, &[3; 50]).await;
    }
    for place in [few.whole(), few.paragraph(1, "p1")] {
        past(&world, &binh, place, &[3]).await;
    }
    let statements = Statements::count(&world).await;
    let mut taken = Vec::new();
    for story in [&few, &story] {
        let root = world
            .get(&format!("/stories/{}/comments", story.slug))
            .await
            .ids()[0];
        for path in routes(story, 1, root) {
            let path = if path.ends_with("counts") {
                path
            } else {
                joined(&path, "limit=50")
            };
            // Once before, for what a new connection asks.
            world.get(&path).await.must_be(200, "");
            statements.taken();
            world.get(&path).await.must_be(200, "");
            let count = statements.taken();
            let most = if path.ends_with("counts") { 2 } else { 4 };
            assert!((1..=most).contains(&count), "{path}: {count} statements");
            taken.push(count);
        }
    }
    let (few, many) = taken.split_at(taken.len() / 2);
    assert_eq!(few, many, "the number depends on the number of comments");
}

/// What readers cannot see has no comments for anybody, and answers exactly like something
/// that never existed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hidden_places_tell_nothing() {
    let world = World::new().await;
    let (chi, ha) = (world.author("chi").await, world.staff("ha").await);
    let binh = world.reader("binh").await;
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 2])
        .await;
    let (on_story, here) = (story.whole(), story.paragraph(1, "p1"));
    let root = world.write(&binh, here, None, "gốc").await;
    world.write(&binh, here, Some(root), "đáp").await;
    let whole = world.write(&binh, on_story, None, "về truyện").await;
    world
        .write(&binh, on_story, Some(whole), "đáp về truyện")
        .await;
    for path in routes(&story, 1, root) {
        world.get(&path).await.must_be(200, "");
    }

    let strange = Story {
        slug: "khong-co".to_owned(),
        chapters: vec![ChapterId::new()],
        ..story.clone()
    };
    let mut unknown = Vec::new();
    for path in routes(&strange, 1, CommentId::new()) {
        let code = match path.split('/').nth(1) {
            Some("stories") => "catalog.story_not_found",
            Some("chapters") => "catalog.chapter_not_found",
            _ => "comment.not_found",
        };
        unknown.push(world.get(&path).await.must_be(404, code).text.clone());
    }
    let strange = world.get("/stories/kiem%00/comments").await;
    strange.must_be(404, "catalog.story_not_found");
    let (id, chapter) = (story.id, story.chapters[0]);
    let of_story = |state: &str| {
        format!("update catalog.stories set review_state = '{state}' where id = '{id}'")
    };
    let of_chapter = |state: &str| {
        format!("update catalog.chapters set state = '{state}' where id = '{chapter}'")
    };
    let deleted = format!("update catalog.stories set deleted_at = now() where id = '{id}'");
    let undeleted = format!("update catalog.stories set deleted_at = null where id = '{id}'");
    let changes = [
        (of_story("hidden"), of_story("approved"), true),
        (of_story("draft"), of_story("approved"), true),
        (deleted, undeleted, true),
        (of_chapter("hidden"), of_chapter("published"), false),
        (of_chapter("deleted"), of_chapter("published"), false),
    ];
    for (close, open, all) in changes {
        world.run(&close).await;
        for (path, unknown) in routes(&story, 1, root).iter().zip(&unknown) {
            for who in [None, Some(&binh), Some(&chi), Some(&ha)] {
                let answer = world.ask(who, "GET", path, None).await;
                if all || !path.starts_with("/stories") {
                    assert_eq!(
                        (answer.status, &answer.text),
                        (404, unknown),
                        "{close} {path}"
                    );
                } else {
                    answer.must_be(200, "");
                }
            }
        }
        let path = format!("/comments/{whole}/replies");
        let wanted = if all { 404 } else { 200 };
        assert_eq!(world.get(&path).await.status, wanted, "{close} {path}");
        world.run(&open).await;
    }

    // A comment without visible replies that is gone is not there either.
    let alone = world.write(&binh, here, None, "một mình").await;
    let path = format!("/comments/{alone}/replies");
    assert!(world.get(&path).await.ids().is_empty());
    world.act(Some(&ha), "hide", alone).await.must_be(204, "");
    world.get(&path).await.must_be(404, "comment.not_found");
}
