//! Read chapters as a bitmap: chapter `n` is bit `n - 1`, the lowest bit of a byte first.
//! What is pinned here is what ST-01 builds on.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::BTreeSet;

use kernel::{AppError, ParagraphId, StoryId, UserId};
use library::api::{ReadMark, StoryState, mark_read, story_state};
use serde_json::json;
use sqlx::PgConnection;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::site::{LIMIT, NOW, Site, Statements};

const fn mark(user: UserId, story: StoryId, chapter_number: u32) -> ReadMark {
    ReadMark {
        user,
        story,
        chapter_number,
    }
}

async fn marked(conn: &mut PgConnection, batch: &[ReadMark]) -> Vec<bool> {
    mark_read(conn, batch)
        .await
        .unwrap_or_else(|e| panic!("mark_read: {e:?}"))
}

/// The bytes as they are stored; empty without a row.
async fn bytes(site: &Site, user: UserId, story: StoryId) -> Vec<u8> {
    let sql = "select read_bitmap from library.story_reads where user_id = $1 and story_id = $2";
    sqlx::query_scalar(sql)
        .bind(user.as_uuid())
        .bind(story.as_uuid())
        .fetch_optional(&site.look)
        .await
        .expect("read the bitmap")
        .unwrap_or_default()
}

/// Every chapter whose bit is set, counted bit by bit.
fn chapters(bitmap: &[u8]) -> BTreeSet<u32> {
    let mut all = BTreeSet::new();
    for (place, byte) in (0_u32..).zip(bitmap) {
        for bit in 0..8 {
            if (byte >> bit) & 1 == 1 {
                all.insert(place * 8 + bit + 1);
            }
        }
    }
    all
}

fn refused(result: Result<Vec<bool>, AppError>, reason: &str) {
    let error = result.expect_err("must be refused");
    assert_eq!((error.status, error.code), (422, "library.invalid"));
    let fields = error.fields.expect("a field is named");
    assert_eq!(json!(fields), json!({"chapterNumber": reason}));
}

#[tokio::test]
async fn or_is_idempotent() {
    let site = Site::new().await;
    let (who, story) = (UserId::new(), StoryId::new());
    let mut conn = site.conn().await;

    // Chapter, byte and bit. 20,000 is the last one.
    let places = [
        (1, 0, 0),
        (8, 0, 7),
        (9, 1, 0),
        (1_000, 124, 7),
        (20_000, 2_499, 7),
    ];
    let mut expected = BTreeSet::new();
    for (chapter, byte, bit) in places {
        let batch = [mark(who, story, chapter)];
        assert_eq!(marked(&mut conn, &batch).await, [false], "{chapter}");
        expected.insert(chapter);
        let first = bytes(&site, who, story).await;
        assert_eq!((first[byte] >> bit) & 1, 1, "chapter {chapter}");
        assert_eq!(chapters(&first), expected, "another bit has changed");
        assert_eq!(first.len() % 128, 0, "grows in steps of 128 bytes");
        assert!(first.len() < byte + 1 + 128, "{} bytes", first.len());
        assert_eq!(marked(&mut conn, &batch).await, [true], "{chapter} again");
        assert_eq!(bytes(&site, who, story).await, first, "a repeat");
    }

    // 0 and 20,001 are refused, and so is everything that came with them.
    let before = site.picture().await;
    for (chapter, reason) in [(0, "too_small"), (20_001, "too_large")] {
        let batch = [mark(who, story, 2), mark(who, story, chapter)];
        refused(mark_read(&mut conn, &batch).await, reason);
    }
    assert_eq!(site.picture().await, before, "nothing may change");
    drop(conn);

    // 20 connections mark the same chapter, and all have read before the first one
    // writes. Without a row they wait at the gate, with one they wait for the row.
    let crowd = site.crowd(20).await;
    for (chapter, others) in [(9, vec![]), (1_500, vec![3])] {
        let (who, story) = (UserId::new(), StoryId::new());
        let mut expected = BTreeSet::from([chapter]);
        for other in &others {
            marked(&mut *site.conn().await, &[mark(who, story, *other)]).await;
            expected.insert(*other);
        }
        let gate = if others.is_empty() {
            Some(site.close_gate("library.story_reads").await)
        } else {
            None
        };
        let mut hold = site.look.begin().await.expect("a transaction");
        sqlx::query("select 1 from library.story_reads where user_id = $1 for update")
            .bind(who.as_uuid())
            .execute(&mut *hold)
            .await
            .expect("hold the row");
        let mut running = JoinSet::new();
        for _ in 0..20 {
            let crowd = crowd.clone();
            running.spawn(async move {
                let mut tx = crowd.begin().await.expect("a transaction");
                let answer = marked(&mut tx, &[mark(who, story, chapter)]).await;
                tx.commit().await.expect("commit");
                answer
            });
        }
        site.waiting(20).await;
        if let Some(gate) = gate {
            gate.open().await;
        }
        hold.rollback().await.expect("let go");
        let answers = timeout(LIMIT, running.join_all()).await.expect("they end");
        let new = answers.iter().filter(|a| **a == [false]).count();
        let old = answers.iter().filter(|a| **a == [true]).count();
        assert_eq!((new, old), (1, 19), "chapter {chapter}");
        assert_eq!(chapters(&bytes(&site, who, story).await), expected);
    }
}

#[tokio::test]
async fn batch_answers_in_its_order() {
    let site = Site::new().await;
    let (binh, mai) = (UserId::new(), UserId::new());
    let mut stories = [StoryId::new(), StoryId::new(), StoryId::new()];
    stories.sort_by_key(StoryId::as_uuid);
    let [one, two, three] = stories;
    let mut conn = site.conn().await;
    assert_eq!(marked(&mut conn, &[]).await, Vec::<bool>::new());
    marked(&mut conn, &[mark(binh, one, 5)]).await;

    let batch = [
        mark(mai, two, 300),
        mark(binh, one, 5),
        mark(binh, two, 5),
        mark(mai, one, 5),
        mark(mai, two, 300), // the same again: the first one in the batch was first
        mark(binh, one, 2_000),
        mark(binh, one, 6),
    ];
    let expected = [false, true, false, false, true, false, false];
    // The caller decides: what is rolled back was never read.
    let mut tx = site.state.db.pool().begin().await.expect("a transaction");
    assert_eq!(marked(&mut tx, &batch).await, expected);
    assert_eq!(marked(&mut tx, &batch).await, [true; 7]);
    tx.rollback().await.expect("roll back");
    assert_eq!(marked(&mut conn, &batch).await, expected, "rolled back");
    for (user, story, read) in [
        (binh, one, vec![5, 6, 2_000]),
        (binh, two, vec![5]),
        (mai, one, vec![5]),
        (mai, two, vec![300]),
        (mai, three, vec![]),
    ] {
        let found = chapters(&bytes(&site, user, story).await);
        assert_eq!(found, BTreeSet::from_iter(read));
    }
    // It marks chapters and nothing else.
    for table in ["library_entries", "reading_progress", "bookmarks"] {
        let sql = format!("select count(*) from library.{table}");
        assert_eq!(site.number(&sql).await, 0, "{table}");
    }

    // As many statements for 1,000 marks as for one.
    let many: Vec<ReadMark> = (1..=1_000)
        .map(|n| mark(if n % 2 == 0 { binh } else { mai }, StoryId::new(), n))
        .collect();
    let counter = Statements::count(&site).await;
    assert_eq!(marked(&mut conn, &many).await, vec![false; 1_000]);
    let taken = counter.taken();
    drop(counter);
    assert!(taken <= 4, "{taken} statements for 1,000 marks");
    drop(conn);

    // Two batches with the same rows in opposite orders: nobody waits for ever.
    let batch: Vec<ReadMark> = [one, two, three].map(|s| mark(binh, s, 7)).to_vec();
    marked(&mut *site.conn().await, &batch).await;
    let mut hold = site.look.begin().await.expect("a transaction");
    sqlx::query(
        "select 1 from library.story_reads where user_id = $1 and story_id = $2 for update",
    )
    .bind(binh.as_uuid())
    .bind(two.as_uuid())
    .execute(&mut *hold)
    .await
    .expect("hold the middle row");
    let mut running = JoinSet::new();
    for (sent, chapter) in [(1, 8), (2, 9)] {
        let mut batch: Vec<ReadMark> = [one, two, three].map(|s| mark(binh, s, chapter)).to_vec();
        if sent == 1 {
            batch.reverse();
        }
        let db = site.state.db.clone();
        running.spawn(async move {
            let mut tx = db.pool().begin().await.expect("a transaction");
            let answer = marked(&mut tx, &batch).await;
            tx.commit().await.expect("commit");
            answer
        });
        site.waiting(sent).await;
    }
    hold.rollback().await.expect("let go");
    let answers = timeout(LIMIT, running.join_all()).await.expect("they end");
    assert_eq!(answers, [[false; 3], [false; 3]]);
}

/// The facade behind the one personal call of the story page.
#[tokio::test]
async fn state_of_one_reader() {
    let site = Site::new().await;
    let (who, other) = (UserId::new(), UserId::new());
    let story = site.story("Trạng thái", 3).await;
    let second = site.story("Khác", 3).await;
    let empty = StoryState {
        in_reading: false,
        is_favorite: false,
        chapter_number: None,
        paragraph_id: None,
        read_bitmap: Vec::new(),
    };
    let both = json!({"inReading": true, "isFavorite": true});
    site.put(other, &story, both).await;
    site.read(other, &story, 2, -5).await;
    site.put(who, &second, json!({"inReading": true})).await;

    let mut conn = site.conn().await;
    let marks = [mark(other, story.id, 3), mark(who, second.id, 3)];
    marked(&mut conn, &marks).await;
    for id in [story.id, StoryId::new()] {
        let state = story_state(&mut conn, who, id).await.expect("a state");
        assert_eq!(state, empty);
    }

    // Each part alone: none of them needs another one.
    marked(&mut conn, &[mark(who, story.id, 1_000)]).await;
    let state = story_state(&mut conn, who, story.id).await.expect("read");
    assert_eq!(chapters(&state.read_bitmap), BTreeSet::from([1_000]));
    assert!(state.read_bitmap.len() <= 128);
    let read_bitmap = state.read_bitmap.clone();
    assert_eq!(
        state,
        StoryState {
            read_bitmap: read_bitmap.clone(),
            ..empty.clone()
        }
    );
    site.put(who, &story, json!({"isFavorite": true})).await;
    let state = story_state(&mut conn, who, story.id).await.expect("shelf");
    assert!(state.is_favorite && !state.in_reading && state.chapter_number.is_none());
    site.read(who, &story, 2, 0).await;
    let counter = Statements::count(&site).await;
    let state = story_state(&mut conn, who, story.id).await.expect("all");
    let taken = counter.taken();
    drop(counter);
    assert_eq!(
        state,
        StoryState {
            in_reading: false,
            is_favorite: true,
            chapter_number: Some(2),
            paragraph_id: Some(ParagraphId::new("p1")),
            read_bitmap,
        }
    );
    assert_eq!(taken, 1, "statements");

    // Taken from the shelf: the place and the read chapters stay.
    let path = format!("/me/library/{}", story.id);
    let gone = site.send(who, "DELETE", path, json!(null)).await;
    assert_eq!(gone.status, 204);
    let state = story_state(&mut conn, who, story.id).await.expect("rest");
    assert_eq!((state.chapter_number, state.is_favorite), (Some(2), false));
    assert_eq!(chapters(&state.read_bitmap), BTreeSet::from([1_000]));
    let times: i64 = sqlx::query_scalar(
        "select count(*) from library.reading_progress where updated_at = $1 and user_id = $2",
    )
    .bind(NOW)
    .bind(who.as_uuid())
    .fetch_one(&site.look)
    .await
    .expect("count");
    assert_eq!(times, 1);
}
