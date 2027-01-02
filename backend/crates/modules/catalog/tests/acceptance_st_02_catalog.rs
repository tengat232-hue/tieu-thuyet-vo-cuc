//! Acceptance tests of ST-02 in `catalog`: what the statistics and the control room ask for.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
#![allow(clippy::pedantic)]

#[path = "support/st02_support.rs"]
mod support;

mod facades {
    use std::collections::BTreeSet;

    use catalog::api::{
        ChapterCursor, OwnChapter, PublishedChapter, chapters_of_story, published_since,
        recent_chapters, stories_of_author,
    };
    use kernel::{PageRequest, StoryId, UserId};
    use platform::testing::TestDb;

    use super::support::{author, beside, chapter, has_index, run, sec, story};

    const STATES: [&str; 6] = [
        "draft",
        "pending_review",
        "approved",
        "rejected",
        "hidden",
        "deleted",
    ];

    /// Only chapters that a reader can open, as CT-04 decides; the first moment belongs to it.
    #[tokio::test]
    async fn published_since_counts_visible_chapters() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let empty = published_since(&mut conn, sec(-1_000)).await.unwrap();
        assert_eq!(empty, []);
        let mut seen = Vec::new();
        for state in STATES {
            let id = story(&mut conn, chi, state, state).await;
            chapter(&mut conn, id, 1, "published", sec(0)).await;
            if state == "approved" {
                seen.push(id);
            }
        }
        // Approved, but without any chapter that counts.
        let old = story(&mut conn, chi, "old", "approved").await;
        chapter(&mut conn, old, 1, "published", sec(-1)).await;
        let many = story(&mut conn, chi, "many", "approved").await;
        for (number, state, second) in [
            (1, "published", -1),
            (2, "published", 0),
            (3, "published", 1),
            (4, "published", 500),
            (5, "hidden", 5),
            (6, "deleted", 5),
            (7, "draft", 5),
            (8, "scheduled", 5),
        ] {
            chapter(&mut conn, many, number, state, sec(second)).await;
        }
        let mut wanted = vec![(seen[0], 1), (many, 3)];
        wanted.sort();
        assert_eq!(published_since(&mut conn, sec(0)).await.unwrap(), wanted);
        let later = published_since(&mut conn, sec(1)).await.unwrap();
        assert_eq!(later, [(many, 2)]);
        // A story that lost its last visible chapter is not visible, whatever the rows say.
        run(
            &mut conn,
            &format!("update catalog.stories set published_chapter_count = 0 where id = '{many}'"),
        )
        .await;
        assert_eq!(published_since(&mut conn, sec(1)).await.unwrap(), []);
    }

    #[tokio::test]
    async fn recent_chapters_by_time() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let none = recent_chapters(&mut conn, None, sec(0), 9).await.unwrap();
        assert_eq!(none, []);
        for state in STATES.iter().filter(|state| **state != "approved") {
            let id = story(&mut conn, chi, state, state).await;
            chapter(&mut conn, id, 1, "published", sec(3)).await;
        }
        let open = story(&mut conn, chi, "Kiếm Tôn", "approved").await;
        for (number, state) in [(7, "hidden"), (8, "deleted"), (9, "draft")] {
            chapter(&mut conn, open, number, state, sec(3)).await;
        }
        let mut wanted = Vec::new();
        for (number, second) in [(1, 4), (2, 1), (3, 3), (4, 3), (5, 2), (6, 6)] {
            let id = chapter(&mut conn, open, number, "published", sec(second)).await;
            wanted.push(PublishedChapter {
                id,
                at: sec(second),
                story: open,
                number,
                story_title: "Kiếm Tôn".to_owned(),
                author: chi,
            });
        }
        wanted.sort_by_key(|row| (row.at.as_offset(), row.id.as_uuid()));

        let all = recent_chapters(&mut conn, None, sec(6), 9).await.unwrap();
        assert_eq!(all, wanted);
        let early = recent_chapters(&mut conn, None, sec(5), 2).await.unwrap();
        assert_eq!(early, wanted[3..5]);
        for (place, row) in wanted.iter().enumerate() {
            let after = Some(ChapterCursor {
                at: row.at,
                id: row.id,
            });
            let next = recent_chapters(&mut conn, after, sec(6), 2).await.unwrap();
            let end = wanted.len().min(place + 3);
            assert_eq!(next, wanted[place + 1..end], "after {place}");
            let next = recent_chapters(&mut conn, after, sec(5), 9).await.unwrap();
            let end = 5.max(place + 1);
            assert_eq!(next, wanted[place + 1..end], "after {place}, until 5");
        }
        let table = "catalog.chapters";
        assert!(has_index(&mut conn, table, "published_at, id", "'published'").await);
    }

    /// The author sees a story in every state but `deleted`; pages lose and repeat nothing.
    #[tokio::test]
    async fn stories_of_author_in_pages() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        let dung = author(&mut conn, "dung").await;
        story(&mut conn, dung, "foreign", "approved").await;
        let mut wanted = BTreeSet::new();
        for state in STATES {
            let id = story(&mut conn, chi, state, state).await;
            if state != "deleted" {
                wanted.insert((id, state.to_owned(), state == "approved"));
            }
        }
        for size in [1, 2, 5, 50] {
            let mut page = PageRequest::new(Some(size));
            let mut found: Vec<(StoryId, String, bool)> = Vec::new();
            for _ in 0..10 {
                let answer = stories_of_author(&mut conn, chi, page.clone()).await;
                let answer = answer.unwrap();
                assert!(answer.items.len() <= usize::from(size), "pages of {size}");
                for item in answer.items {
                    assert_eq!(item.author_id, chi);
                    found.push((item.id, item.title, item.visible));
                }
                page.cursor = answer.next_cursor;
                if page.cursor.is_none() {
                    break;
                }
            }
            assert!(page.cursor.is_none(), "pages of {size} come to an end");
            let in_order: Vec<_> = wanted.iter().cloned().collect();
            assert_eq!(found, in_order, "sorted by id, pages of {size}");
        }
        let nobody = stories_of_author(&mut conn, UserId::new(), PageRequest::new(None)).await;
        let nobody = nobody.unwrap();
        assert!(nobody.items.is_empty() && nobody.next_cursor.is_none());
    }

    /// What was published once and is not deleted, also in a hidden story.
    #[tokio::test]
    async fn chapters_of_a_story() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let chi = author(&mut conn, "chi").await;
        for state in ["approved", "hidden"] {
            let id = story(&mut conn, chi, state, state).await;
            let other = story(&mut conn, chi, "other", "approved").await;
            chapter(&mut conn, other, 1, "published", sec(0)).await;
            let mut wanted = Vec::new();
            for (number, state) in [
                (10, "published"),
                (2, "hidden"),
                (1, "published"),
                (3, "deleted"),
                (4, "draft"),
                (5, "scheduled"),
            ] {
                let id = chapter(&mut conn, id, number, state, sec(0)).await;
                if matches!(state, "published" | "hidden") {
                    wanted.push(OwnChapter {
                        id,
                        number,
                        title: format!("Chương {number}"),
                    });
                }
            }
            wanted.sort_by_key(|row| row.number);
            let found = chapters_of_story(&mut conn, id).await.unwrap();
            assert_eq!(found, wanted, "{state}");
        }
        let none = chapters_of_story(&mut conn, StoryId::new()).await.unwrap();
        assert_eq!(none, []);
    }
}
