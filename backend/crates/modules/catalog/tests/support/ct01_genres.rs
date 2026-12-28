//! CT-01: the genre tree and the tags. PROTECTED: a module branch must not change this file.

use std::sync::Arc;
use std::time::Duration;

use catalog::api::testing::ensure_tags;
use kernel::{AppError, slugify};
use platform::BackgroundTasks;
use serde_json::{Value, json};
use sqlx::PgConnection;
use tokio::sync::Barrier;
use uuid::Uuid;

use crate::support::{
    NewStory, PUBLIC_60, World, author, escaped, genre, in_genres, modules, run, with_tags,
};

type Row = (i16, Option<i16>, String, String, i32);

/// The genres that the owner approved. The main genres have the ids 1 to 9, their children the
/// ids 10 to 29, both in this order.
#[rustfmt::skip]
const APPROVED: [(&str, &[&str]); 9] = [
    ("Tiên hiệp", &["Tu chân", "Hồng hoang"]),
    ("Huyền huyễn", &["Dị giới", "Cao võ", "Hệ thống"]),
    ("Kiếm hiệp", &["Võ lâm"]),
    ("Đô thị", &["Đời thường", "Dị năng", "Thương trường", "Thanh xuân vườn trường"]),
    ("Ngôn tình", &["Ngôn tình hiện đại", "Ngôn tình cổ đại", "Xuyên không", "Trọng sinh"]),
    ("Khoa huyễn", &["Mạt thế", "Võng du"]),
    ("Lịch sử", &["Quân sự", "Dã sử"]),
    ("Kinh dị", &["Linh dị", "Trinh thám"]),
    ("Phiêu lưu", &[]),
];

/// The rows of the approved genres, by id.
fn approved() -> Vec<Row> {
    let mut found: Vec<(Option<i16>, &str)> = APPROVED.iter().map(|top| (None, top.0)).collect();
    for (parent, (_, children)) in (1..).zip(APPROVED) {
        found.extend(children.iter().map(|name| (Some(parent), *name)));
    }
    (1..)
        .zip(found)
        .map(|(id, (parent, name))| (id, parent, slugify(name), name.to_owned(), i32::from(id)))
        .collect()
}

async fn tree(conn: &mut PgConnection) -> Vec<Row> {
    sqlx::query_as(
        "select id, parent_id, slug::text, name, sort_order from catalog.genres order by id",
    )
    .fetch_all(conn)
    .await
    .expect("genres")
}

/// Starts the background tasks as `vocuc serve` does, and stops them at once.
async fn start_the_program(world: &World) {
    let tasks = BackgroundTasks::start(&modules(), &world.state());
    let unfinished = tasks.stop(Duration::from_secs(20)).await;
    assert!(unfinished.is_empty(), "still running: {unfinished:?}");
}

/// The items of a list of names, as `(slug, storyCount)`.
fn counts(items: &Value) -> Vec<(String, u64)> {
    let items = items.as_array().unwrap_or_else(|| panic!("{items}"));
    items
        .iter()
        .map(|item| {
            let slug = item["slug"].as_str().expect("slug").to_owned();
            (slug, item["storyCount"].as_u64().expect("storyCount"))
        })
        .collect()
}

fn count_of(items: &Value, slug: &str) -> Option<u64> {
    let found = counts(items).into_iter().find(|(name, _)| name == slug);
    found.map(|(_, count)| count)
}

/// Each one lacks one thing that a visible story has.
#[rustfmt::skip]
fn unseen() -> [NewStory<'static>; 7] {
    let public = NewStory::public;
    [
        NewStory { state: "hidden", ..public("bi-an") },
        NewStory { state: "draft", ..public("nhap") },
        NewStory { state: "pending_review", ..public("cho-duyet") },
        NewStory { state: "rejected", ..public("tu-choi") },
        NewStory { state: "deleted", ..public("da-xoa") },
        NewStory { deleted: true, ..public("vua-xoa") },
        NewStory { chapter: "draft", ..public("chua-co-chuong") },
    ]
}

/// Stories in several genres of one family, and stories that nobody may see.
async fn family(conn: &mut PgConnection) {
    let who = author(conn, "Mộc Lan").await;
    genre(conn, 30001, None, "acc-cha", 9001).await;
    genre(conn, 30002, Some(30001), "acc-con-a", 2).await;
    genre(conn, 30003, Some(30001), "acc-con-b", 1).await;
    genre(conn, 30004, Some(30001), "acc-con-c", 3).await;
    genre(conn, 30005, None, "acc-rieng", 9000).await;
    for (slug, genres) in [
        ("mot-con", &[30002][..]),
        ("hai-con", &[30002, 30003]),
        ("cha-va-con", &[30001, 30004]),
        ("ca-nha", &[30001, 30002, 30003, 30004]),
        ("chi-cha", &[30001]),
    ] {
        let id = NewStory::public(slug).insert(conn, who).await;
        in_genres(conn, id, genres).await;
    }
    for story in unseen() {
        let id = story.insert(conn, who).await;
        in_genres(conn, id, &[30001, 30002, 30005]).await;
        let tags = ensure_tags(conn, &["Chỉ Truyện Ẩn", "Tu Luyện"]).await;
        with_tags(conn, id, &tags.unwrap()).await;
    }
}

#[tokio::test]
async fn distinct_count() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    start_the_program(&world).await;
    let seeded = tree(&mut conn).await;
    assert!(
        !seeded.is_empty(),
        "the start of the program seeds the genres"
    );
    family(&mut conn).await;

    let answer = world.get("/genres").await;
    assert_eq!((answer.status, answer.cache.as_str()), (200, PUBLIC_60));
    let genres = answer.json();
    let items = genres["items"].as_array().expect("items");
    assert_eq!(
        items.len(),
        2 + seeded.iter().filter(|g| g.1.is_none()).count()
    );
    // Ours stand last, by `sort_order` and not by id; the children as well.
    let ours = json!([
        {"id": 30005, "slug": "acc-rieng", "name": "Loại acc-rieng", "storyCount": 0,
         "children": []},
        {"id": 30001, "slug": "acc-cha", "name": "Loại acc-cha", "storyCount": 5, "children": [
            {"id": 30003, "slug": "acc-con-b", "name": "Loại acc-con-b", "storyCount": 2},
            {"id": 30002, "slug": "acc-con-a", "name": "Loại acc-con-a", "storyCount": 3},
            {"id": 30004, "slug": "acc-con-c", "name": "Loại acc-con-c", "storyCount": 2},
        ]},
    ]);
    assert_eq!(json!(items[items.len() - 2..]), ours);

    // The list of a genre holds exactly the stories that its number counts.
    for (slug, count) in [("acc-cha", 5), ("acc-con-a", 3), ("acc-rieng", 0)] {
        let list = world.ok(&format!("/stories?genre={slug}")).await;
        assert_eq!(list["items"].as_array().unwrap().len(), count, "{slug}");
    }

    // One tag, with the first spelling. No public answer names it before a story uses it.
    let spellings = ["Tu Luyện", "tu luyen", "TU  LUYỆN"];
    let ids = ensure_tags(&mut conn, &spellings).await.unwrap();
    assert!(ids[0] == ids[1] && ids[1] == ids[2], "{ids:?}");
    let popular = world.ok("/tags/popular").await;
    assert_eq!(
        popular,
        json!({"items": []}),
        "only invisible stories use a tag"
    );
    let story: Uuid =
        sqlx::query_scalar("select id from catalog.stories where slug = 'chi-cha'")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
    with_tags(&mut conn, story, &ids[..1]).await;
    world.later(300);
    let popular = world.ok("/tags/popular").await;
    let tag = json!({"slug": "tu-luyen", "name": "Tu Luyện", "storyCount": 1});
    assert_eq!(popular, json!({"items": [tag]}));

    // A second start changes nothing, also not what does not come from the seed.
    let before = tree(&mut conn).await;
    start_the_program(&world).await;
    assert_eq!(tree(&mut conn).await, before);
}

#[tokio::test]
async fn seeded_tree() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    assert!(
        tree(&mut conn).await.is_empty(),
        "no migration seeds the genres"
    );
    // Two processes that start at the same moment.
    let both = async { tokio::join!(start_the_program(&world), start_the_program(&world)) };
    tokio::time::timeout(Duration::from_secs(30), both)
        .await
        .expect("two starts at once wait for each other");
    let expected = approved();
    assert_eq!(expected.len(), 29);
    assert_eq!(tree(&mut conn).await, expected);

    // A row that somebody damaged is repaired; its id, and with it its stories, stay.
    run(
        &mut conn,
        "update catalog.genres set name = 'Sai', sort_order = 77",
    )
    .await;
    start_the_program(&world).await;
    assert_eq!(tree(&mut conn).await, expected);

    let shown = world.ok("/genres").await;
    let names = |items: &Value| -> Vec<String> {
        let items = items.as_array().expect("a list").iter();
        items
            .map(|item| item["name"].as_str().expect("name").to_owned())
            .collect()
    };
    assert_eq!(names(&shown["items"]), APPROVED.map(|top| top.0));
    for (top, (name, children)) in shown["items"].as_array().unwrap().iter().zip(APPROVED) {
        assert_eq!(names(&top["children"]), children, "{name}");
    }
}

#[tokio::test]
async fn one_tag_per_name() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    // Composed and decomposed, both cases, `đ`, more white space.
    let names = [
        "Đấu Khí",
        "đấu khí",
        "DAU KHI",
        "Đa\u{302}\u{301}u Khi\u{301}",
        "dau  khi",
    ];
    let ids = ensure_tags(&mut conn, &names).await.unwrap();
    assert_eq!(ids, vec![ids[0]; names.len()]);
    // The ids come in the order of the names.
    let more = ensure_tags(&mut conn, &["Hệ Thống", "DAU KHI", "Trùng Sinh"]).await;
    let more = more.unwrap();
    assert!(more[1] == ids[0] && more[0] != ids[0] && more[0] != more[2]);
    assert_eq!(
        ensure_tags(&mut conn, &[]).await.unwrap(),
        Vec::<Uuid>::new()
    );
    let rows: Vec<(String, String)> =
        sqlx::query_as("select slug::text, name from catalog.tags order by slug")
            .fetch_all(&mut *conn)
            .await
            .unwrap();
    let expected = [
        ("dau-khi", "Đấu Khí"),
        ("he-thong", "Hệ Thống"),
        ("trung-sinh", "Trùng Sinh"),
    ];
    let rows: Vec<(&str, &str)> = rows.iter().map(|(s, n)| (s.as_str(), n.as_str())).collect();
    assert_eq!(rows, expected);
}

/// Two authors save the same new tags at once, in the opposite order.
#[tokio::test]
async fn one_tag_when_two_authors_save_at_once() {
    let world = World::new().await;
    let rounds = async {
        for round in 0..50 {
            let start = Arc::new(Barrier::new(2));
            let save = |names: [String; 2]| {
                let (db, start) = (world.t.db.clone(), start.clone());
                async move {
                    let mut tx = db.pool().begin().await.expect("a transaction");
                    start.wait().await;
                    let ids = ensure_tags(&mut tx, &[&names[0], &names[1]]).await?;
                    tx.commit().await.expect("commit");
                    Ok::<Vec<Uuid>, AppError>(ids)
                }
            };
            let (left, right) = tokio::join!(
                save([format!("Kiếm {round}"), format!("Đao {round}")]),
                save([format!("dao {round}"), format!("kiem {round}")]),
            );
            let left = left.unwrap_or_else(|e| panic!("round {round}: {e}"));
            let right = right.unwrap_or_else(|e| panic!("round {round}: {e}"));
            assert_eq!([left[0], left[1]], [right[1], right[0]], "round {round}");
        }
    };
    tokio::time::timeout(Duration::from_secs(60), rounds)
        .await
        .expect("the two wait for each other");
    let rows: i64 = sqlx::query_scalar("select count(*) from catalog.tags")
        .fetch_one(world.t.db.pool())
        .await
        .unwrap();
    assert_eq!(rows, 100);
}

#[tokio::test]
async fn cached_for_five_minutes() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    family(&mut conn).await;
    let who = author(&mut conn, "Mai").await;
    let tag = ensure_tags(&mut conn, &["Hệ Thống"]).await.unwrap();
    for round in 0..2 {
        let genres = world.get("/genres").await;
        let tags = world.get("/tags/popular").await;
        assert_eq!((tags.status, tags.cache.as_str()), (200, PUBLIC_60));
        let count = count_of(&genres.json()["items"], "acc-rieng");
        assert_eq!(count, Some(round));
        let count = count_of(&tags.json()["items"], "he-thong");
        assert_eq!(count, (round > 0).then_some(round));

        let slug = format!("them-{round}");
        let story = NewStory::public(&slug).insert(&mut conn, who).await;
        in_genres(&mut conn, story, &[30005]).await;
        with_tags(&mut conn, story, &tag).await;
        world.later(299);
        assert_eq!(world.get("/genres").await, genres, "299 s, round {round}");
        assert_eq!(
            world.get("/tags/popular").await,
            tags,
            "299 s, round {round}"
        );
        world.later(1);
    }
    let count = count_of(&world.ok("/genres").await["items"], "acc-rieng");
    assert_eq!(count, Some(2));
}

#[tokio::test]
async fn popular_order_and_limit() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    run(
        &mut conn,
        "insert into catalog.tags (id, slug, name)
         select gen_random_uuid(), 'nhan-' || lpad(((n * 37) % 110)::text, 3, '0'),
             'Nhãn ' || (n * 37) % 110
         from generate_series(1, 110) n",
    )
    .await;
    // Tag n has n % 5 + 1 stories: many equal counts.
    for number in 0..5 {
        let slug = format!("truyen-{number}");
        let story = NewStory::public(&slug).insert(&mut conn, who).await;
        run(
            &mut conn,
            &format!(
                "insert into catalog.story_tags (story_id, tag_id)
                 select '{story}', id from catalog.tags
                 where right(slug::text, 3)::int % 5 >= {number}"
            ),
        )
        .await;
    }
    let mut all: Vec<(String, u64)> = (0..110)
        .map(|n| (format!("nhan-{n:03}"), n % 5 + 1))
        .collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let shown = world.ok("/tags/popular").await;
    assert_eq!(counts(&shown["items"]), all[..100]);

    // One of them blocked: the next one moves up.
    world.block(&["NHÃN 4", "nhan 009"]).await;
    world.later(300);
    let shown = world.ok("/tags/popular").await;
    // "Nhãn 4" normalises to `nhan-4`, which is no tag here; `nhan-009` is one.
    all.retain(|(slug, _)| slug != "nhan-009");
    assert_eq!(counts(&shown["items"]), all[..100]);
}

/// Every public answer that could name a tag, as one text.
async fn all_public_answers(world: &World) -> String {
    let mut all = String::new();
    for path in [
        "/genres",
        "/tags/popular",
        "/stories",
        "/stories?tag=he-thong",
        "/stories/kiem-ton",
        "/stories/kiem-ton/chapters",
        "/stories/kiem-ton/thread",
        "/stories/kiem-ton/chapters/1",
    ] {
        let answer = world.get(path).await;
        assert_eq!(answer.status, 200, "{path}: {answer:?}");
        all += &answer.text;
    }
    all
}

#[tokio::test]
async fn blocked_tag_is_in_no_answer() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let story = NewStory::public("kiem-ton").insert(&mut conn, who).await;
    let tags = ensure_tags(&mut conn, &["Đấu Khí", "Hệ Thống"])
        .await
        .unwrap();
    with_tags(&mut conn, story, &tags).await;
    let unknown = world.get("/stories?tag=khong-co").await;
    assert_eq!((unknown.status, unknown.cache.as_str()), (200, PUBLIC_60));
    assert_eq!(unknown.json(), json!({"items": [], "nextCursor": null}));

    let open = all_public_answers(&world).await;
    assert_eq!(
        open.matches("dau-khi").count(),
        2,
        "popular tags and story: {open}"
    );
    let asked = ["dau-khi", "DAU-KHI", "Đấu Khí", "đấu khí", "dau khi"];
    for spelling in [
        "Đấu Khí",
        "dau khi",
        "ĐẤU  KHÍ",
        "Đa\u{302}\u{301}u Khi\u{301}",
        "dau-khi",
    ] {
        world.block(&["Tà Đạo", spelling]).await;
        world.later(300);
        let shut = all_public_answers(&world).await;
        for word in ["dau-khi", "Đấu Khí"] {
            assert!(!shut.contains(word), "blocked as {spelling:?}: {shut}");
        }
        assert_eq!(
            shut.matches("he-thong").count(),
            2,
            "the other tag stays: {shut}"
        );
        for tag in asked {
            let answer = world.get(&format!("/stories?tag={}", escaped(tag))).await;
            assert_eq!(
                answer, unknown,
                "blocked as {spelling:?}, asked for {tag:?}"
            );
        }
        let rows: i64 = sqlx::query_scalar("select count(*) from catalog.story_tags")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert_eq!(rows, 2, "the rows stay in the database");

        world.block(&["Tà Đạo"]).await;
        world.later(300);
        assert_eq!(all_public_answers(&world).await, open, "open again");
        let list = world.ok("/stories?tag=dau-khi").await;
        assert_eq!(list["items"][0]["slug"], "kiem-ton");
    }
}
