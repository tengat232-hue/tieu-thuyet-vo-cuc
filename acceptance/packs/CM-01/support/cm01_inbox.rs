//! The comments on the stories of one author.
//!
//! PROTECTED: a module branch must not change this file.

use kernel::{Capability, CommentId, StoryId};
use serde_json::{Value, json};

use crate::support::{MINUTE, Person, Random, Statements, Story, World};

const INBOX: &str = "/studio/comments";

/// Every page of the list, and the ids in it.
async fn all(world: &World, who: &Person, query: &str, limit: usize) -> Vec<CommentId> {
    let mut seen = Vec::new();
    let mut next = String::new();
    loop {
        let path = format!("{INBOX}?limit={limit}{query}{next}");
        let page = world.ask(Some(who), "GET", &path, None).await;
        seen.extend(page.ids());
        match page.next() {
            Some(cursor) => {
                assert_eq!(page.ids().len(), limit, "{path}");
                next = format!("&cursor={cursor}");
            }
            None => return seen,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_own_stories() {
    let (world, mut random) = (World::new().await, Random::new());
    let (chi, dung) = (world.author("chi").await, world.author("dung").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let mut stories: Vec<(Story, bool)> = Vec::new();
    for (slug, of_chi) in [
        ("a", true),
        ("b", true),
        ("c", true),
        ("d", false),
        ("e", false),
    ] {
        let author = if of_chi { &chi } else { &dung };
        let story = world.story(author, slug, "approved", &["published"]).await;
        stories.push((story, of_chi));
    }
    // 500 comments of four people on five stories, a quarter of them not visible any more.
    let mut wanted: Vec<(CommentId, StoryId)> = Vec::new();
    let mut roots: Vec<(CommentId, usize)> = Vec::new();
    let mut conn = world.conn().await;
    for number in 0..500 {
        let at = random.below(stories.len());
        let (story, of_chi) = &stories[at];
        let author = if *of_chi { &chi } else { &dung };
        let who = [&chi, &dung, &binh, &mai][random.below(4)];
        let place = if random.below(2) == 0 {
            story.whole()
        } else {
            story.chapter(1)
        };
        let parent = roots
            .iter()
            .rev()
            .find(|(_, story)| *story == at && number % 3 == 0);
        let state = ["visible", "visible", "visible", "hidden"][random.below(4)];
        let id = CommentId::new();
        sqlx::query(
            "insert into community.comments (id, story_id, chapter_id, parent_id, user_id,
                 story_author_id, body, state, hidden_by, is_author_reply, created_at)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $5 = $6, $10)",
        )
        .bind(id)
        .bind(story.id)
        .bind(place.chapter)
        .bind(parent.map(|(id, _)| *id))
        .bind(who.id)
        .bind(author.id)
        .bind(format!("số {number} {state}"))
        .bind(state)
        .bind((state == "hidden").then_some("staff"))
        .bind(world.now() + time::Duration::seconds(number))
        .execute(&mut *conn)
        .await
        .unwrap();
        if parent.is_none() {
            roots.push((id, at));
        }
        if *of_chi && who.id != chi.id && state == "visible" {
            wanted.push((id, story.id));
        }
    }
    drop(conn);
    wanted.reverse();
    let ids = |of: Option<StoryId>| -> Vec<CommentId> {
        let of_story = wanted
            .iter()
            .filter(|(_, story)| of.is_none_or(|of| of == *story));
        of_story.map(|(id, _)| *id).collect()
    };
    assert!(wanted.len() > 100);
    for limit in [20, 50] {
        assert_eq!(all(&world, &chi, "", limit).await, ids(None));
    }
    for (story, of_chi) in &stories {
        // A foreign story is an empty list: it does not say whose it is.
        let wanted = if *of_chi {
            ids(Some(story.id))
        } else {
            Vec::new()
        };
        let query = format!("&storyId={}", story.id);
        assert_eq!(
            all(&world, &chi, &query, 20).await,
            wanted,
            "{}",
            story.slug
        );
    }
    let first = world.ask(Some(&chi), "GET", INBOX, None).await;
    assert_eq!(first.ids(), ids(None)[..20], "twenty without a limit");
    assert_eq!(first.cache.as_deref(), Some("private, no-store"));
    assert!(!first.text.contains("hidden"));

    // The stories of somebody else are theirs.
    let of_dung = all(&world, &dung, "", 50).await;
    assert!(!of_dung.is_empty());
    assert!(of_dung.iter().all(|id| !ids(None).contains(id)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn not_answered() {
    let world = World::new().await;
    let (chi, dung) = (world.author("chi").await, world.author("dung").await);
    let (binh, mai) = (world.reader("binh").await, world.reader("mai").await);
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    let here = story.paragraph(1, "p1");
    let open = "&unanswered=true";
    let root = world.write(&binh, here, None, "gốc").await;
    let other = world.write(&mai, here, None, "gốc khác").await;
    let before = world.write(&mai, here, Some(root), "hỏi trước").await;
    assert_eq!(all(&world, &chi, open, 20).await, [before, other, root]);

    // Somebody else's reply is no answer, also when that person is an author elsewhere.
    let of_dung = world
        .write(&dung, here, Some(root), "không phải tác giả")
        .await;
    assert_eq!(
        all(&world, &chi, open, 20).await,
        [of_dung, before, other, root]
    );
    // The author answers the thread: everything in it up to now is answered.
    let answer = world.write(&chi, here, Some(before), "tác giả đây").await;
    assert_eq!(all(&world, &chi, open, 20).await, [other]);
    // What comes after the answer is new again.
    let after = world.write(&binh, here, Some(root), "hỏi tiếp").await;
    assert_eq!(all(&world, &chi, open, 20).await, [after, other]);
    assert_eq!(
        all(&world, &chi, open, 1).await,
        [after, other],
        "over pages"
    );
    let everything = [after, of_dung, before, other, root];
    assert_eq!(all(&world, &chi, "", 20).await, everything);
    assert_eq!(all(&world, &chi, "&unanswered=false", 20).await, everything);

    // An answer that is hidden or deleted is none.
    world.act(Some(&chi), "hide", answer).await.must_be(204, "");
    assert_eq!(all(&world, &chi, open, 20).await, everything);
    world
        .act(Some(&chi), "restore", answer)
        .await
        .must_be(204, "");
    assert_eq!(all(&world, &chi, open, 20).await, [after, other]);
    world
        .act(Some(&chi), "delete", answer)
        .await
        .must_be(204, "");
    assert_eq!(all(&world, &chi, open, 20).await, everything);
}

#[tokio::test]
async fn one_query_for_the_comments() {
    let world = World::new().await;
    let (chi, binh) = (world.author("chi").await, world.reader("binh").await);
    let mai = world.reader("mai").await;
    let story = world
        .story(&chi, "kiem", "approved", &["published"; 2])
        .await;
    let other = world.story(&chi, "khac", "approved", &["published"]).await;
    let first = world.write(&binh, story.whole(), None, "về truyện").await;
    let statements = Statements::count(&world).await;
    let count = async || {
        world
            .ask(Some(&chi), "GET", INBOX, None)
            .await
            .must_be(200, "");
        statements.taken();
        world
            .ask(Some(&chi), "GET", INBOX, None)
            .await
            .must_be(200, "");
        statements.taken()
    };
    count().await;
    let root = world
        .write(&mai, story.paragraph(2, "p1"), None, "gốc")
        .await;
    let few = count().await;
    for number in 0..6 {
        for (who, place) in [(&binh, other.chapter(1)), (&mai, story.chapter(1))] {
            let text = format!("số {number}");
            world.write(who, place, None, &text).await;
        }
    }
    let last = world
        .write(&binh, story.paragraph(2, "p1"), Some(root), "đáp")
        .await;
    let many = count().await;
    // The comments, and one question each for stories, chapters and names.
    assert!((1..=4).contains(&many), "{many} statements");
    assert_eq!(few, many, "the number depends on the number of comments");
    drop(statements);

    // The whole answer for a reply. A story that is hidden now still has its comments here.
    let hide = "update catalog.stories set review_state = 'hidden'";
    world.run(hide).await;
    let page = world
        .ask(Some(&chi), "GET", &format!("{INBOX}?limit=50"), None)
        .await;
    let items = page.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 15);
    let wanted = json!({
        "id": last, "state": "visible", "author": binh.named(), "isAuthorReply": false,
        "body": "đáp", "createdAt": items[0]["createdAt"], "edited": false,
        "paragraphId": "p1", "chapterNumber": 2, "replyCount": 0, "replies": [],
        "story": {"id": story.id, "slug": "kiem", "title": "Kiếm Tôn kiem <b>"},
    });
    assert_eq!(items[0], wanted);
    assert_eq!(items[14]["id"], json!(first));
    assert_eq!(items[14]["chapterNumber"], Value::Null);
    // The comment itself says how many replies it has, without showing them.
    let root = items.iter().find(|item| item["id"] == json!(root)).unwrap();
    assert_eq!(
        (&root["replyCount"], &root["replies"]),
        (&json!(1), &json!([]))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parameters_and_rights() {
    let world = World::new().await;
    let (chi, dung) = (world.author("chi").await, world.author("dung").await);
    let binh = world.reader("binh").await;
    let story = world.story(&chi, "kiem", "approved", &["published"]).await;
    for number in 0..3 {
        world
            .write(&binh, story.whole(), None, &format!("số {number}"))
            .await;
        world.later(MINUTE);
    }
    world
        .ask(None, "GET", INBOX, None)
        .await
        .must_be(401, "auth.required");
    let without = chi.clone().without(Capability::StoryCreate);
    for who in [&binh, &without] {
        let answer = world.ask(Some(who), "GET", INBOX, None).await;
        answer.must_be(403, "auth.forbidden");
    }
    for (query, fields) in [
        ("limit=0", json!({"limit": "too_small"})),
        ("limit=51", json!({"limit": "too_large"})),
        ("unanswered=1", json!({"unanswered": "invalid"})),
        ("storyId=kiem", json!({"storyId": "invalid"})),
        (
            "storyId=&unanswered=&limit=x",
            json!({"storyId": "invalid", "unanswered": "invalid", "limit": "invalid"}),
        ),
    ] {
        let answer = world
            .ask(Some(&chi), "GET", &format!("{INBOX}?{query}"), None)
            .await;
        answer.must_be(422, "comment.bad_filter");
        assert_eq!(answer.fields, fields, "{query}");
    }
    let page = world
        .ask(Some(&chi), "GET", &format!("{INBOX}?limit=2"), None)
        .await;
    let cursor = page.next().expect("one more");
    for query in [
        "cursor=".to_owned(),
        "cursor=x".to_owned(),
        format!("cursor={cursor}&unanswered=true"),
        format!("cursor={cursor}&storyId={}", story.id),
    ] {
        let answer = world
            .ask(Some(&chi), "GET", &format!("{INBOX}?{query}"), None)
            .await;
        answer.must_be(422, "pagination.bad_cursor");
    }
    // In other hands the cursor opens nothing: it holds a place in the list, not a right.
    let answer = world
        .ask(
            Some(&dung),
            "GET",
            &format!("{INBOX}?cursor={cursor}"),
            None,
        )
        .await;
    assert!(!answer.text.contains("số"), "{}", answer.text);
}
