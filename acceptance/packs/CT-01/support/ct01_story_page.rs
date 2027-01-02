//! CT-01: what the story page asks for. PROTECTED: a module branch must not change this file.

use catalog::api::testing::ensure_tags;
use kernel::{MediaId, Timestamp, UserId};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::support::{
    Answer, NOW, NewStory, PUBLIC_30, PUBLIC_60, World, author, escaped, genre, in_genres, run,
    with_tags,
};

/// The four routes of a story; the address is put in place of `{slug}`.
const ROUTES: [&str; 4] = [
    "/stories/{slug}",
    "/stories/{slug}/chapters",
    "/stories/{slug}/thread",
    "/stories/{slug}/chapters/1",
];
const STATES: [&str; 6] = [
    "approved",
    "draft",
    "pending_review",
    "rejected",
    "hidden",
    "deleted",
];

async fn ask(world: &World, route: &str, slug: &str) -> Answer {
    world.get(&route.replace("{slug}", slug)).await
}

async fn old_slug(conn: &mut PgConnection, slug: &str, story: Uuid) {
    sqlx::query("insert into catalog.story_slug_history (slug, story_id) values ($1, $2)")
        .bind(slug)
        .bind(story)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("history {slug}: {e}"));
}

/// Every state, with and without a published chapter, once public or never, deleted or not.
#[tokio::test]
async fn state_table() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let unknown = ask(&world, ROUTES[0], "khong-co").await;
    let missing = json!({"error": {"code": "catalog.story_not_found",
        "message": "catalog.story_not_found", "requestId": "acc-ct-01"}});
    assert_eq!((unknown.status, unknown.cache.as_str()), (404, PUBLIC_30));
    assert_eq!(unknown.json(), missing);
    let gone = json!({"error": {"code": "story.gone", "message": "story.gone",
        "requestId": "acc-ct-01"}});

    let mut seen = [0; 3];
    for state in STATES {
        for chapter in ["published", "draft", "hidden"] {
            for (was_public, deleted) in
                [(true, false), (false, false), (true, true), (false, true)]
            {
                let slug = format!(
                    "{}-{chapter}-{was_public}-{deleted}",
                    state.replace('_', "-")
                );
                let story = NewStory {
                    slug: &slug,
                    state,
                    chapter,
                    was_public,
                    deleted,
                };
                let id = story.insert(&mut conn, who).await;
                let old = format!("cu-{slug}");
                old_slug(&mut conn, &old, id).await;
                for route in ROUTES {
                    for asked in [&slug, &old] {
                        let answer = ask(&world, route, asked).await;
                        let place = format!("{route} of {asked}");
                        if state == "approved" && chapter == "published" && !deleted {
                            let good = (200, PUBLIC_60);
                            let found = (answer.status, answer.cache.as_str());
                            assert_eq!(found, good, "{place}: {answer:?}");
                            seen[0] += 1;
                        } else if state == "hidden" && was_public && !deleted {
                            let found = (answer.status, answer.cache.as_str());
                            assert_eq!(found, (410, PUBLIC_30), "{place}: {answer:?}");
                            assert_eq!(answer.json(), gone, "{place}");
                            seen[1] += 1;
                        } else {
                            // Byte for byte what an address says that never existed.
                            assert_eq!(answer, unknown, "{place}");
                            seen[2] += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(seen, [16, 24, 536]);

    // The routes agree about unknown and about wrong addresses.
    for route in ROUTES {
        assert_eq!(ask(&world, route, "khong-co").await, unknown, "{route}");
        for wrong in ["Hoa", "a_b", "a%20b", "a".repeat(81).as_str()] {
            let answer = ask(&world, route, wrong).await;
            let found = (answer.status, answer.code());
            assert_eq!(
                found,
                (422, "catalog.bad_slug".to_owned()),
                "{route}: {wrong}"
            );
        }
    }
}

#[tokio::test]
async fn old_slugs_in_one_step() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let id = NewStory::public("ten-mot").insert(&mut conn, who).await;
    let rename = |to: &str| {
        // As CT-02 will do it: the old name goes into the history once.
        format!(
            "insert into catalog.story_slug_history (slug, story_id)
                 select slug, id from catalog.stories where id = '{id}' on conflict do nothing;
             update catalog.stories set slug = '{to}' where id = '{id}'"
        )
    };
    run(&mut conn, &rename("ten-hai")).await;
    run(&mut conn, &rename("ten-ba")).await;
    for (current, old) in [
        ("ten-ba", ["ten-mot", "ten-hai"]),
        // Back to the first name, which stays in the history too.
        ("ten-mot", ["ten-hai", "ten-ba"]),
    ] {
        if current == "ten-mot" {
            run(&mut conn, &rename(current)).await;
        }
        let story = world.get(&format!("/stories/{current}")).await;
        assert_eq!(story.status, 200, "{story:?}");
        let body = story.json();
        assert_eq!((&body["slug"], &body["id"]), (&json!(current), &json!(id)));
        assert!(body.get("redirect").is_none(), "{body}");
        for old in old {
            let answer = world.get(&format!("/stories/{old}")).await;
            assert_eq!((answer.status, answer.cache.as_str()), (200, PUBLIC_60));
            assert_eq!(answer.json(), json!({"redirect": current}), "{old}");
            // The others answer at once, as for the current address.
            for route in &ROUTES[1..] {
                let direct = ask(&world, route, current).await;
                assert_eq!(direct.status, 200, "{direct:?}");
                assert_eq!(ask(&world, route, old).await, direct, "{route} of {old}");
            }
        }
    }
    let chapter = world.ok("/stories/ten-ba/chapters/1").await;
    assert_eq!(chapter["storySlug"], "ten-mot");
}

async fn cover(conn: &mut PgConnection, owner: UserId, story: Uuid) -> Value {
    let id = MediaId::new();
    sqlx::query(
        "insert into identity.users (id, handle, email, display_name, status)
         values ($1, 'moc_lan', 'moc.lan@example.com', 'Mộc Lan', 'active')",
    )
    .bind(owner)
    .execute(&mut *conn)
    .await
    .expect("insert user");
    sqlx::query(
        "insert into media.media (id, owner_id, purpose, state, sha256, dominant_rgb)
         values ($1, $2, 'cover', 'ready', $3, $4)",
    )
    .bind(id)
    .bind(owner)
    .bind(vec![7_u8; 32])
    .bind(vec![0xA0_u8, 0x10, 0x05])
    .execute(&mut *conn)
    .await
    .expect("insert cover");
    sqlx::query("update catalog.stories set cover_media_id = $1 where id = $2")
        .bind(id)
        .bind(story)
        .execute(&mut *conn)
        .await
        .expect("set cover");
    let sizes = media::api::variants(conn, &[id]).await.unwrap();
    let sizes = sizes.first().expect("one picture");
    assert!(sizes.s.is_some() && sizes.m.is_some() && sizes.l.is_some());
    json!({"s": sizes.s, "m": sizes.m, "l": sizes.l, "color": "#a01005"})
}

#[tokio::test]
async fn full_answer() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let id = NewStory::public("kiem-ton").insert(&mut conn, who).await;
    let bare = NewStory::public("moi-tinh").insert(&mut conn, who).await;

    // A new story: every field is there, also the empty ones.
    let mut expected = json!({
        "id": bare, "slug": "moi-tinh", "title": "Truyện moi-tinh", "synopsis": "",
        "author": {"userId": who, "penName": "Mộc Lan", "handle": null},
        "progress": "ongoing", "publishedChapterCount": 1, "wordCount": 3,
        "firstPublishedAt": "2027-01-15T10:00:00Z", "lastChapterAt": "2027-01-15T10:00:00Z",
        "chapters": [
            {"number": 1, "title": "Chương đầu", "publishedAt": "2027-01-15T10:00:00Z"},
        ],
        "cover": null, "genres": [], "tags": [], "totalReads": 0, "followerCount": 0,
        "commentCount": 0, "ratingAvg": null, "ratingCount": 0,
    });
    assert_eq!(world.ok("/stories/moi-tinh").await, expected);

    genre(&mut conn, 30001, None, "acc-cha", 2).await;
    genre(&mut conn, 30002, Some(30001), "acc-con", 9).await;
    genre(&mut conn, 30003, None, "acc-ba", 1).await;
    in_genres(&mut conn, id, &[30002, 30003]).await;
    let tags = ensure_tags(&mut conn, &["Trùng Sinh", "Hệ Thống", "Đấu Khí"]).await;
    with_tags(&mut conn, id, &tags.unwrap()).await;
    run(
        &mut conn,
        &format!(
            "update catalog.stories set synopsis = E'Dòng một\\n<script>🐉', progress = 'hiatus',
                 word_count = 5000000000, first_published_at = '2026-03-01 00:00Z',
                 title = 'Kiếm Tôn <b>' where id = '{id}';
             insert into catalog.story_counters (story_id, total_reads, follower_count,
                 comment_count, rating_count, rating_sum, rating_sq_sum)
             values ('{id}', 6000000000, 12, 34, 8, 33, 141)"
        ),
    )
    .await;
    let new = json!({
        "id": id, "slug": "kiem-ton", "title": "Kiếm Tôn <b>",
        "synopsis": "Dòng một\n<script>🐉", "progress": "hiatus", "wordCount": 5_000_000_000_u64,
        "author": {"userId": who, "penName": "Mộc Lan", "handle": "moc_lan"},
        "firstPublishedAt": "2026-03-01T00:00:00Z",
        "cover": cover(&mut conn, who, id).await,
        "genres": [
            {"slug": "acc-ba", "name": "Loại acc-ba"},
            {"slug": "acc-con", "name": "Loại acc-con"},
        ],
        "tags": [
            {"slug": "dau-khi", "name": "Đấu Khí"},
            {"slug": "he-thong", "name": "Hệ Thống"},
            {"slug": "trung-sinh", "name": "Trùng Sinh"},
        ],
        "totalReads": 6_000_000_000_u64, "followerCount": 12, "commentCount": 34,
        // The plain mean, as on the card; only the order of the list uses the other one.
        "ratingAvg": 4.125, "ratingCount": 8,
    });
    for (field, value) in new.as_object().unwrap() {
        expected[field] = value.clone();
    }
    assert_eq!(world.ok("/stories/kiem-ton").await, expected);
}

fn at(seconds: i64) -> OffsetDateTime {
    NOW - Duration::days(400) + Duration::seconds(seconds)
}

/// `count` numbers from 1; every seventh chapter is hidden, and two drafts have no number.
async fn many_chapters(conn: &mut PgConnection, story: Uuid, count: i32) -> Vec<Value> {
    run(
        conn,
        &format!(
            "delete from catalog.chapter_revisions where chapter_id in
                 (select id from catalog.chapters where story_id = '{story}');
             delete from catalog.chapters where story_id = '{story}';
             insert into catalog.chapters (id, story_id, number, title, state, published_at,
                 word_count)
             select md5('{story}' || n)::uuid, '{story}', n, 'Chương ' || n || ': Gió',
                 (case when n % 7 = 0 then 'hidden' else 'published' end)::catalog.chapter_state,
                 timestamptz '2027-01-15 10:00Z' - interval '400 days' + n * interval '1 s',
                 n * 3
             from generate_series(1, {count}) n order by md5(n::text);
             insert into catalog.chapters (id, story_id, title, state)
             values (gen_random_uuid(), '{story}', 'Nháp', 'draft'),
                 (gen_random_uuid(), '{story}', 'Hẹn giờ', 'scheduled');
             update catalog.stories set published_chapter_count = {count} - {count} / 7
             where id = '{story}'"
        ),
    )
    .await;
    let ids: Vec<(i32, Uuid)> = sqlx::query_as(
        "select number, id from catalog.chapters
         where story_id = $1 and state = 'published' order by number",
    )
    .bind(story)
    .fetch_all(conn)
    .await
    .unwrap();
    ids.iter()
        .map(|(number, id)| {
            json!({
                "id": id, "number": number, "title": format!("Chương {number}: Gió"),
                "publishedAt": Timestamp::from_offset(at(i64::from(*number))),
                "wordCount": number * 3,
            })
        })
        .collect()
}

#[tokio::test]
async fn chapters_over_three_pages() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let id = NewStory::public("dai").insert(&mut conn, who).await;
    let other = NewStory::public("khac").insert(&mut conn, who).await;
    many_chapters(&mut conn, other, 30).await;
    // 3,500 numbers with 500 holes: exactly 3,000 chapters.
    let all = many_chapters(&mut conn, id, 3_500).await;
    assert_eq!(all.len(), 3_000);

    // 1,000 is the size of a page when nobody asks for another, and the largest.
    for (query, size, pages) in [
        ("", 1_000, 3),
        ("limit=1000", 1_000, 3),
        ("limit=999", 999, 4),
    ] {
        let mut read = Vec::new();
        let mut cursor = String::new();
        for page in 1..=pages {
            let answer = world
                .get(&format!("/stories/dai/chapters?{query}{cursor}"))
                .await;
            assert_eq!((answer.status, answer.cache.as_str()), (200, PUBLIC_60));
            let body = answer.json();
            let items = body["items"].as_array().unwrap().clone();
            let left = all.len() - read.len();
            assert_eq!(items.len(), left.min(size), "{query}, page {page}");
            read.extend(items);
            let next = body.get("nextCursor").expect("nextCursor is always there");
            assert_eq!(
                next.is_null(),
                page == pages,
                "{query}, page {page}: {next}"
            );
            cursor = format!("&cursor={}", escaped(next.as_str().unwrap_or_default()));
        }
        // Not `assert_eq!`: it would print 3,000 chapters.
        let wrong = read
            .iter()
            .zip(&all)
            .find(|(found, wanted)| found != wanted);
        assert!(wrong.is_none(), "{query}: {wrong:?}");
        assert_eq!(read.len(), all.len(), "{query}");
    }

    // A chapter that is hidden between two pages takes no other one with it.
    let page = world.ok("/stories/dai/chapters?limit=10").await;
    let hide = "update catalog.chapters set state = 'hidden' where number = 11 and story_id = ";
    run(&mut conn, &format!("{hide}'{id}'")).await;
    let cursor = escaped(page["nextCursor"].as_str().unwrap());
    let page = world
        .ok(&format!("/stories/dai/chapters?limit=1&cursor={cursor}"))
        .await;
    assert_eq!(all[9]["number"], 11, "the last one of the first page");
    assert_eq!(page["items"], json!([all[10]]));

    let short = world.ok("/stories/khac/chapters").await;
    assert_eq!(short["items"].as_array().unwrap().len(), 26);
    for (query, code, fields) in [
        (
            "limit=0",
            "catalog.bad_filter",
            json!({"limit": "too_small"}),
        ),
        (
            "limit=1001",
            "catalog.bad_filter",
            json!({"limit": "too_large"}),
        ),
        (
            "limit=x&cursor=x",
            "catalog.bad_filter",
            json!({"limit": "invalid"}),
        ),
        ("cursor=x", "pagination.bad_cursor", json!({})),
        ("cursor=e30", "pagination.bad_cursor", json!({})),
    ] {
        let answer = world.get(&format!("/stories/dai/chapters?{query}")).await;
        let error = &answer.json()["error"];
        assert_eq!(
            (answer.status, &error["code"]),
            (422, &json!(code)),
            "{query}"
        );
        assert_eq!(error["fields"], fields, "{query}");
    }
}

#[tokio::test]
async fn thread_of_published_chapters() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let id = NewStory::public("dai").insert(&mut conn, who).await;
    let empty = world.get("/stories/dai/thread").await;
    assert_eq!((empty.status, empty.cache.as_str()), (200, PUBLIC_60));
    assert_eq!(empty.json(), json!({"chapterCount": 1, "milestones": []}));

    many_chapters(&mut conn, id, 30).await;
    // Every fifth chapter, the hidden 7 and 14, and both chapters without a number. The
    // positions run against the numbers.
    run(
        &mut conn,
        &format!(
            "insert into catalog.story_milestones (story_id, chapter_id, title, position)
             select story_id, id, 'Mốc ' || coalesce(number::text, title),
                 100 - coalesce(number, 50)
             from catalog.chapters
             where story_id = '{id}' and (number is null or number % 5 = 0 or number in (7, 14))"
        ),
    )
    .await;
    let milestones: Vec<Value> = (1..=6)
        .map(|n| json!({"number": n * 5, "title": format!("Mốc {}", n * 5)}))
        .collect();
    let thread = world.ok("/stories/dai/thread").await;
    assert_eq!(
        thread,
        json!({"chapterCount": 26, "milestones": milestones})
    );
}
