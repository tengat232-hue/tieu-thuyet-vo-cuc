//! CT-01: the story list. PROTECTED: a module branch must not change this file.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use kernel::UserId;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::support::{
    Answer, NewStory, ORDER_JOB, PUBLIC_60, Random, World, author, escaped, genre, get, modules,
    run,
};

const SORTS: [&str; 4] = ["updated", "reads", "rating", "new"];
/// A small genre: fewer than 2,000 of 50,000 stories.
const SMALL: &str = "acc-nho";

/// One story as the database holds it.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    visible: bool,
    updated: f64,
    new: f64,
    reads: i64,
    ratings: i32,
    sum: i64,
    squares: i64,
    progress: String,
    chapters: i32,
    genres: Vec<String>,
    tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Filter {
    genre: Option<&'static str>,
    tag: Option<&'static str>,
    progress: Option<&'static str>,
    length: Option<&'static str>,
}

impl Filter {
    fn random(random: &mut Random) -> Self {
        let mut pick = |values: &[&'static str]| {
            // Mostly a value, so that many lists are short enough to read them often.
            let at = random.below(values.len() * 4 / 3 + 1);
            values.get(at).copied()
        };
        Self {
            genre: pick(&["acc-cha", "acc-con-a", "acc-con-b", "acc-con-c", SMALL]),
            tag: pick(&["nhan-lon", "nhan-nho"]),
            progress: pick(&["ongoing", "completed", "hiatus"]),
            length: pick(&["short", "medium", "long"]),
        }
    }

    fn matches(&self, row: &Row) -> bool {
        let length = match row.chapters {
            ..100 => "short",
            100..=500 => "medium",
            _ => "long",
        };
        row.visible
            && self.genre.is_none_or(|g| row.genres.iter().any(|r| r == g))
            && self.tag.is_none_or(|t| row.tags.iter().any(|r| r == t))
            && self.progress.is_none_or(|p| p == row.progress)
            && self.length.is_none_or(|l| l == length)
    }

    fn path(&self, sort: &str) -> String {
        let mut path = format!("/stories?sort={sort}");
        for (name, value) in [
            ("genre", self.genre),
            ("tag", self.tag),
            ("progress", self.progress),
            ("length", self.length),
        ] {
            if let Some(value) = value {
                path += &format!("&{name}={value}");
            }
        }
        path
    }
}

/// The mean of all ratings and C, as in ALGORITHMS-MATH section 4, from the ratings
/// (count, sum, sum of squares) of each story.
fn prior(stories: &[(f64, f64, f64)]) -> (f64, f64) {
    let rated: Vec<_> = stories.iter().filter(|s| s.0 > 0.0).collect();
    let total = |f: &dyn Fn(&(f64, f64, f64)) -> f64| rated.iter().map(|s| f(s)).sum::<f64>();
    let mean = total(&|s| s.1) / total(&|s| s.0);
    let within = total(&|s| s.2 - s.1 * s.1 / s.0) / total(&|s| s.0 - 1.0);
    let big: Vec<_> = rated.iter().filter(|s| s.0 >= 5.0).collect();
    if big.len() < 2 {
        return (mean, 50.0);
    }
    let count = big.len() as f64;
    let middle = big.iter().map(|s| s.1 / s.0).sum::<f64>() / count;
    let spread = big
        .iter()
        .map(|s| (s.1 / s.0 - middle).powi(2))
        .sum::<f64>()
        / (count - 1.0);
    let noise = big.iter().map(|s| within / s.0).sum::<f64>() / count;
    let between = spread - noise;
    if between <= 0.0 {
        return (mean, 50.0);
    }
    (mean, (within / between).clamp(3.0, 50.0))
}

/// The ids in the order of this sort: one full sort, equal values by id, the largest first.
fn sorted(rows: &[Row], filter: Filter, sort: &str) -> Vec<Uuid> {
    let numbers = |row: &Row| (f64::from(row.ratings), row.sum as f64, row.squares as f64);
    let visible: Vec<_> = rows.iter().filter(|r| r.visible).map(numbers).collect();
    let (mean, c) = prior(&visible);
    let value = |row: &Row| match sort {
        "updated" => row.updated,
        "new" => row.new,
        "reads" => row.reads as f64,
        _ => (row.sum as f64 + c * mean) / (f64::from(row.ratings) + c),
    };
    let mut list: Vec<(f64, Uuid)> = rows
        .iter()
        .filter(|row| filter.matches(row))
        .map(|row| (value(row), row.id))
        .collect();
    list.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    for pair in list.windows(2) {
        let gap = pair[0].0 - pair[1].0;
        assert!(
            gap == 0.0 || gap > 1e-6,
            "the test data are too close: {gap}"
        );
    }
    list.into_iter().map(|(_, id)| id).collect()
}

async fn rows(conn: &mut PgConnection) -> Vec<Row> {
    sqlx::query_as(
        "select s.id, s.progress::text as progress, s.published_chapter_count as chapters,
             s.review_state = 'approved' and s.published_chapter_count > 0
                 and s.deleted_at is null as visible,
             extract(epoch from s.last_chapter_at)::float8 as updated,
             extract(epoch from s.first_published_at)::float8 as new,
             coalesce(k.total_reads, 0) as reads, coalesce(k.rating_count, 0) as ratings,
             coalesce(k.rating_sum, 0) as sum, coalesce(k.rating_sq_sum, 0) as squares,
             array(select g.slug::text from catalog.story_genres l join catalog.genres g
                       on g.id = l.genre_id where l.story_id = s.id
                   union select p.slug::text from catalog.story_genres l join catalog.genres g
                       on g.id = l.genre_id join catalog.genres p on p.id = g.parent_id
                   where l.story_id = s.id) as genres,
             array(select t.slug::text from catalog.story_tags l join catalog.tags t
                       on t.id = l.tag_id where l.story_id = s.id) as tags
         from catalog.stories s left join catalog.story_counters k on k.story_id = s.id",
    )
    .fetch_all(conn)
    .await
    .expect("the stories")
}

/// `count` stories with many equal values. One in five is not visible, one in five has no
/// counters yet.
async fn load(conn: &mut PgConnection, count: usize) {
    let who = author(conn, "Mộc Lan").await;
    genre(conn, 30001, None, "acc-cha", 1).await;
    genre(conn, 30002, Some(30001), "acc-con-a", 1).await;
    genre(conn, 30003, Some(30001), "acc-con-b", 2).await;
    genre(conn, 30004, Some(30001), "acc-con-c", 3).await;
    genre(conn, 30005, None, SMALL, 2).await;
    let times = count / 100;
    run(
        conn,
        &format!(
            "create temporary table n as select n, md5('truyen' || n)::uuid as id
                 from generate_series(1, {count}) n;
             insert into catalog.stories (id, slug, author_id, title, review_state, progress,
                 published_chapter_count, first_published_at, last_chapter_at, deleted_at)
             select id, 'truyen-' || n, '{who}', 'Truyện ' || n,
                 (case when n % 11 = 0
                     then (array['hidden', 'draft', 'pending_review', 'rejected', 'deleted'])
                         [n / 11 % 5 + 1]
                     else 'approved' end)::catalog.review_state,
                 (array['ongoing', 'completed', 'hiatus'])[n / 7 % 3 + 1]::catalog.story_progress,
                 case when n % 13 = 0 then 0
                     else (array[1, 50, 99, 100, 101, 499, 500, 501, 1200])[n * 5 % 9 + 1] end,
                 timestamptz '2026-01-01 00:00Z' + (n::bigint * 104729 % ({times} - 1)) * interval '1 h',
                 timestamptz '2026-12-01 00:00Z' + (n::bigint * 7919 % {times}) * interval '1 min',
                 case when n % 17 = 0 then timestamptz '2027-01-01 00:00Z' end
             from n;
             insert into catalog.story_counters
                 (story_id, total_reads, rating_count, rating_sum, rating_sq_sum)
             select id, n * 31 % 40 * 1000, c, 5 * (c - low) + v * low,
                 25 * (c - low) + v * v * low
             from n, lateral (select (array[0, 1, 2, 5, 12, 80])[n * 7 % 6 + 1] as c,
                         1 + n % 3 as v) a,
                 lateral (select c * (n % 4) / 3 as low) b
             where n % 5 <> 0;
             insert into catalog.story_genres (story_id, genre_id)
             select id, g from n, (values (10, 30001), (4, 30002), (6, 30003), (15, 30004),
                 (28, 30005)) l (step, g) where n % step = 0;
             insert into catalog.tags (id, slug, name)
                 values (gen_random_uuid(), 'nhan-lon', 'Nhãn Lớn'),
                     (gen_random_uuid(), 'nhan-nho', 'Nhãn Nhỏ');
             insert into catalog.story_tags (story_id, tag_id)
             select n.id, t.id from n, catalog.tags t
             where n % case t.slug when 'nhan-lon' then 3 else 40 end = 0;
             drop table n",
        ),
    )
    .await;
}

/// The planner knows the tables, as it does on the server.
async fn analyze(world: &World) {
    let mut conn = world.conn().await;
    run(&mut conn, "vacuum (analyze) catalog.stories").await;
    run(&mut conn, "vacuum (analyze) catalog.story_counters").await;
    run(&mut conn, "vacuum (analyze) catalog.story_genres").await;
    run(&mut conn, "vacuum (analyze) catalog.story_tags").await;
}

fn ids(page: &Value) -> Vec<Uuid> {
    let items = page["items"].as_array().unwrap_or_else(|| panic!("{page}"));
    let id = |item: &Value| item["id"].as_str().expect("id").parse().expect("a UUID");
    items.iter().map(id).collect()
}

fn next(page: &Value) -> Option<String> {
    let cursor = page.get("nextCursor").expect("nextCursor is always there");
    assert!(cursor.is_null() || cursor.is_string(), "{cursor}");
    cursor.as_str().map(escaped)
}

/// Reads the whole list. Page number i (from 0) has the size `size(i)`.
async fn read_all(
    world: &World,
    path: &str,
    size: impl Fn(usize) -> usize,
    expected: &[Uuid],
    hint: &str,
) {
    let mut read: Vec<Uuid> = Vec::new();
    let mut cursor = String::new();
    for number in 0.. {
        let limit = size(number);
        let page = world.ok(&format!("{path}&limit={limit}{cursor}")).await;
        let found = ids(&page);
        let end = (read.len() + limit).min(expected.len());
        let wanted = &expected[read.len()..end];
        assert_eq!(found, wanted, "page {number} by {limit}: {path} ({hint})");
        read.extend(found);
        match next(&page) {
            Some(more) => cursor = format!("&cursor={more}"),
            None => break,
        }
        // Also when the last page is exactly full.
        assert!(
            read.len() < expected.len(),
            "an empty page follows: {path} ({hint})"
        );
    }
    assert_eq!(
        read.len(),
        expected.len(),
        "the end came early: {path} ({hint})"
    );
}

async fn check_sort(world: &World, rows: &[Row], sort: &str, filters: Vec<Filter>, hint: &str) {
    for filter in filters {
        let expected = sorted(rows, filter, sort);
        let path = filter.path(sort);
        for size in [20, 50] {
            read_all(world, &path, |_| size, &expected, hint).await;
        }
        // Pages of one story, and then on with the same cursor and another size.
        let size = |number| if number < 12 { 1 } else { 50 };
        read_all(world, &path, size, &expected, hint).await;
    }
}

#[tokio::test]
async fn pages_equal_full_sort() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    load(&mut conn, 5_000).await;
    analyze(&world).await;
    world.refresh_order().await;
    let rows = rows(&mut conn).await;
    let mut random = Random::new();
    let hint = format!("seed {}", random.0);
    println!("{hint}");
    let mut filters = || {
        let mut list = vec![Filter::default()];
        list.resize_with(20, || Filter::random(&mut random));
        list
    };
    // Side by side, because each of them mostly waits for the database.
    let [updated, reads, rating, new] = SORTS;
    tokio::join!(
        check_sort(&world, &rows, updated, filters(), &hint),
        check_sort(&world, &rows, reads, filters(), &hint),
        check_sort(&world, &rows, rating, filters(), &hint),
        check_sort(&world, &rows, new, filters(), &hint),
    );

    // A family with exactly as many stories as one or two pages hold.
    let all = sorted(&rows, Filter::default(), "updated");
    run(
        &mut conn,
        "insert into catalog.tags (id, slug, name)
         values (gen_random_uuid(), 'dung-40', 'Đúng 40')",
    )
    .await;
    sqlx::query(
        "insert into catalog.story_tags (story_id, tag_id)
         select unnest($1::uuid[]), id from catalog.tags where slug = 'dung-40'",
    )
    .bind(&all[..40])
    .execute(&mut *conn)
    .await
    .unwrap();
    for size in [1, 20, 39, 40, 41, 50] {
        let path = "/stories?sort=updated&tag=dung-40";
        read_all(&world, path, |_| size, &all[..40], "40 stories").await;
    }

    // What nobody asks for: 20 stories, by the last chapter.
    let plain = world.get("/stories").await;
    assert_eq!((plain.status, plain.cache.as_str()), (200, PUBLIC_60));
    assert_eq!(ids(&plain.json()), all[..20]);
    assert_eq!(world.get("/stories?sort=updated&limit=20").await, plain);
}

fn refused(answer: &Answer, code: &str, fields: Option<Value>) {
    let error = &answer.json()["error"];
    assert_eq!(
        (answer.status, error["code"].as_str()),
        (422, Some(code)),
        "{answer:?}"
    );
    if let Some(fields) = fields {
        assert_eq!(error["fields"], fields, "{answer:?}");
    }
    assert!(!answer.cache.contains("public"), "{answer:?}");
}

#[tokio::test]
async fn cursor_and_limit() {
    const BAD_CURSOR: &str = "pagination.bad_cursor";
    const BAD_FILTER: &str = "catalog.bad_filter";
    let world = World::new().await;
    let mut conn = world.conn().await;
    load(&mut conn, 500).await;
    world.refresh_order().await;

    let base = "genre=acc-cha&tag=nhan-lon&progress=ongoing&length=short";
    let first = world
        .ok(&format!("/stories?{base}&sort=reads&limit=2"))
        .await;
    let cursor = next(&first).expect("more than two");
    let on = format!("/stories?{base}&sort=reads&cursor={cursor}");
    let second = world.ok(&on).await;
    assert!(
        !ids(&second).is_empty(),
        "the cursor works with its own filters"
    );
    let turned = format!(
        "/stories?limit=20&cursor={cursor}&length=short&progress=ongoing&sort=reads\
         &tag=nhan-lon&genre=acc-cha"
    );
    assert_eq!(world.ok(&turned).await, second, "in another order");

    for other in [
        "sort=updated&genre=acc-cha&tag=nhan-lon&progress=ongoing&length=short",
        "sort=new&genre=acc-cha&tag=nhan-lon&progress=ongoing&length=short",
        "sort=rating&genre=acc-cha&tag=nhan-lon&progress=ongoing&length=short",
        "genre=acc-cha&tag=nhan-lon&progress=ongoing&length=short",
        "sort=reads&genre=acc-con-a&tag=nhan-lon&progress=ongoing&length=short",
        "sort=reads&genre=acc-cha&tag=nhan-nho&progress=ongoing&length=short",
        "sort=reads&genre=acc-cha&tag=nhan-lon&progress=hiatus&length=short",
        "sort=reads&genre=acc-cha&tag=nhan-lon&progress=ongoing&length=long",
        "sort=reads&tag=nhan-lon&progress=ongoing&length=short",
        "sort=reads&genre=nhan-lon&tag=acc-cha&progress=ongoing&length=short",
        "sort=reads",
    ] {
        let answer = world
            .get(&format!("/stories?{other}&cursor={cursor}"))
            .await;
        refused(&answer, BAD_CURSOR, None);
    }
    let raw = first["nextCursor"].as_str().unwrap();
    for broken in [
        "",
        "x",
        "!!!",
        "bnVsbA",
        "e30",
        "W10",
        &raw[..raw.len() - 3],
        &raw[1..],
        format!("{raw}{raw}").as_str(),
    ] {
        let path = format!("/stories?{base}&sort=reads&cursor={}", escaped(broken));
        refused(&world.get(&path).await, BAD_CURSOR, None);
    }

    for (limit, count) in [("1", 1), ("20", 20), ("49", 49), ("50", 50)] {
        let page = world.ok(&format!("/stories?limit={limit}")).await;
        assert_eq!(ids(&page).len(), count);
    }
    for (query, fields) in [
        ("limit=0", json!({"limit": "too_small"})),
        ("limit=51", json!({"limit": "too_large"})),
        ("limit=70000", json!({"limit": "too_large"})),
        ("limit=99999999999999999999", json!({"limit": "too_large"})),
        ("limit=-1", json!({"limit": "invalid"})),
        ("limit=abc", json!({"limit": "invalid"})),
        ("limit=2.5", json!({"limit": "invalid"})),
        ("limit=%2B7", json!({"limit": "invalid"})),
        ("sort=hot", json!({"sort": "invalid"})),
        ("sort=READS", json!({"sort": "invalid"})),
        ("progress=done", json!({"progress": "invalid"})),
        ("length=100", json!({"length": "invalid"})),
        // All of them at once, and before the cursor is looked at.
        (
            "sort=x&progress=x&length=x&limit=x&cursor=x",
            json!({"sort": "invalid", "progress": "invalid", "length": "invalid",
                "limit": "invalid"}),
        ),
    ] {
        let answer = world.get(&format!("/stories?{query}")).await;
        refused(&answer, BAD_FILTER, Some(fields));
    }

    // An unknown genre or tag is an empty list, as a tag without a visible story is.
    for query in [
        "genre=khong-co",
        "tag=khong-co",
        "genre=nhan-lon",
        "tag=acc-cha",
    ] {
        let answer = world.ok(&format!("/stories?{query}")).await;
        assert_eq!(answer, json!({"items": [], "nextCursor": null}), "{query}");
    }
}

/// The story at the border of two pages disappears before the second page is read.
#[tokio::test]
async fn border_story_disappears() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    load(&mut conn, 300).await;
    world.refresh_order().await;
    let rows = rows(&mut conn).await;
    for sort in SORTS {
        let all = sorted(&rows, Filter::default(), sort);
        let page = world.ok(&format!("/stories?sort={sort}&limit=20")).await;
        assert_eq!(ids(&page), all[..20], "{sort}");
        let border = all[19];
        let change = |state: &str| {
            format!("update catalog.stories set review_state = '{state}' where id = '{border}'")
        };
        run(&mut conn, &change("hidden")).await;
        let cursor = next(&page).expect("more than 20");
        let page = world
            .ok(&format!("/stories?sort={sort}&cursor={cursor}"))
            .await;
        assert_eq!(ids(&page), all[20..40], "{sort}");
        run(&mut conn, &change("approved")).await;
    }
}

#[tokio::test]
async fn card_and_length() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let mut expected = BTreeMap::new();
    for (chapters, length) in [
        (1, "short"),
        (99, "short"),
        (100, "medium"),
        (500, "medium"),
        (501, "long"),
    ] {
        let slug = format!("truyen-{chapters}");
        let id = NewStory::public(&slug).insert(&mut conn, who).await;
        run(
            &mut conn,
            &format!(
                "update catalog.stories set published_chapter_count = {chapters},
                     progress = 'hiatus' where id = '{id}';
                 insert into catalog.story_counters
                     (story_id, total_reads, rating_count, rating_sum, rating_sq_sum)
                 values ('{id}', {chapters}, 2, 9, 41)"
            ),
        )
        .await;
        let card = json!({
            "id": id, "slug": slug, "title": format!("Truyện {slug}"),
            "author": {"userId": who, "penName": "Mộc Lan", "handle": null},
            "progress": "hiatus", "publishedChapterCount": chapters,
            "lastChapterAt": "2027-01-15T10:00:00Z", "cover": null,
            "totalReads": chapters, "ratingAvg": 4.5, "ratingCount": 2,
        });
        let list: &mut Vec<Value> = expected.entry(length).or_default();
        list.push(card);
    }
    for (length, mut cards) in expected {
        let page = world.ok(&format!("/stories?length={length}")).await;
        let mut found = page["items"].as_array().unwrap().clone();
        for list in [&mut found, &mut cards] {
            list.sort_by_key(|card| card["id"].as_str().unwrap().to_owned());
        }
        assert_eq!(found, cards, "{length}");
        assert_eq!(page["nextCursor"], Value::Null);
    }
}

/// Ratings of one story: so many of 5, of 1 and of 3 stars.
type Stars = (i32, i32, i32);

async fn load_ratings(conn: &mut PgConnection, who: UserId, stories: &[Stars]) {
    run(
        conn,
        "delete from catalog.story_counters; delete from catalog.stories",
    )
    .await;
    for (number, (five, one, three)) in stories.iter().enumerate() {
        run(
            conn,
            &format!(
                "insert into catalog.stories (id, slug, author_id, title, review_state,
                     published_chapter_count, first_published_at, last_chapter_at)
                 values (md5('{number}')::uuid, 'truyen-{number}', '{who}', 'Truyện', 'approved',
                     1, '2026-12-01 00:00Z', '2026-12-01 00:00Z');
                 insert into catalog.story_counters
                     (story_id, rating_count, rating_sum, rating_sq_sum)
                 values (md5('{number}')::uuid, {five} + {one} + {three},
                     5 * {five} + {one} + 3 * {three}, 25 * {five} + {one} + 9 * {three})"
            ),
        )
        .await;
    }
    // Nobody sees this story, so its 900 bad ratings change nothing.
    run(
        conn,
        &format!(
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, first_published_at, last_chapter_at)
             values (md5('an')::uuid, 'truyen-an', '{who}', 'Truyện', 'hidden', 1,
                 '2026-12-01 00:00Z', '2026-12-01 00:00Z');
             insert into catalog.story_counters
                 (story_id, rating_count, rating_sum, rating_sq_sum)
             values (md5('an')::uuid, 900, 900, 900)"
        ),
    )
    .await;
}

/// `C` comes from the ratings, and one good rating does not reach the top.
#[tokio::test]
async fn rating_order_comes_from_the_data() {
    let few = |fives: i32| -> Vec<Stars> {
        let all = (0..fives).flat_map(|a| (0..3).flat_map(move |b| (0..2).map(move |c| (a, b, c))));
        all.filter(|(a, b, c)| (1..5).contains(&(a + b + c)))
            .collect()
    };
    let mut middle: Vec<Stars> = (0..40)
        .map(|i| (2 + i * 7 % 13, 1 + i * 5 % 9, i * 3 % 4))
        .collect();
    middle.extend(few(4));
    let mut same: Vec<Stars> = (2..22).map(|k| (2 * k, k, 0)).collect();
    same.extend(few(4));
    let mut one_large: Vec<Stars> = vec![(9, 3, 2)];
    one_large.extend(few(3));
    let mut clear: Vec<Stars> = (0..8).map(|i| (20 + i, 0, i % 3)).collect();
    clear.extend((0..8).map(|i| (0, 20 + i, i % 4)));
    clear.extend((0..8).map(|i| (i % 4, i % 3, 1)));

    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    for (name, stories, low, high) in [
        ("C between the limits", middle, 13.7, 13.8),
        ("no difference between stories", same, 50.0, 50.0),
        (
            "fewer than two stories with 5 ratings",
            one_large,
            50.0,
            50.0,
        ),
        ("a clear difference", clear, 3.0, 3.0),
    ] {
        load_ratings(&mut conn, who, &stories).await;
        world.refresh_order().await;
        let rows = rows(&mut conn).await;
        let seen = rows.iter().filter(|row| row.visible);
        let numbers = seen.map(|r| (f64::from(r.ratings), r.sum as f64, r.squares as f64));
        let (_, c) = prior(&numbers.collect::<Vec<_>>());
        assert!(
            (low..=high).contains(&c),
            "{name}: the test means another C than {c}"
        );
        let expected = sorted(&rows, Filter::default(), "rating");
        assert_eq!(expected.len(), stories.len());
        read_all(&world, "/stories?sort=rating", |_| 50, &expected, name).await;
    }
}

/// The reference of this test agrees with the shared vectors.
#[test]
fn reference_agrees_with_the_vectors() {
    let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.."),
        std::path::PathBuf::from,
    );
    let file = std::fs::read_to_string(root.join("testdata/vectors/math.release1.json")).unwrap();
    let vectors: Value = serde_json::from_str(&file).unwrap();
    let vector = &vectors["empirical_bayes_C"];
    let stories: Vec<(f64, f64, f64)> = vector["stories_ratings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|story| {
            let ratings: Vec<f64> = serde_json::from_value(story.clone()).unwrap();
            let squares = ratings.iter().map(|r| r * r).sum();
            (ratings.len() as f64, ratings.iter().sum(), squares)
        })
        .collect();
    let (_, c) = prior(&stories);
    let expected = vector["expected_C"].as_f64().unwrap();
    assert!((c / expected - 1.0).abs() < 1e-9, "{c} is not {expected}");
}

/// The job runs every ten minutes, so it writes only what has changed.
#[tokio::test]
async fn order_job_writes_only_changes() {
    let every: Vec<Option<Duration>> = modules()
        .iter()
        .flat_map(|module| module.schedules)
        .filter(|schedule| schedule.kind == ORDER_JOB)
        .map(|schedule| schedule.every)
        .collect();
    assert_eq!(every, [Some(Duration::from_secs(600))]);

    let world = World::new().await;
    let mut conn = world.conn().await;
    load(&mut conn, 300).await;
    world.refresh_order().await;
    // `xmin` is the transaction that wrote the row.
    let versions = "select id, xmin::text from catalog.stories order by id";
    let before: Vec<(Uuid, String)> = sqlx::query_as(versions)
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    world.refresh_order().await;
    let after: Vec<(Uuid, String)> = sqlx::query_as(versions)
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    assert_eq!(after, before, "nothing has changed, but rows were written");

    // New reads count from the next run on.
    let rows = rows(&mut conn).await;
    let last = *sorted(&rows, Filter::default(), "reads").last().unwrap();
    run(
        &mut conn,
        &format!(
            "insert into catalog.story_counters (story_id, total_reads) values ('{last}', 9999999)
             on conflict (story_id) do update set total_reads = excluded.total_reads"
        ),
    )
    .await;
    world.refresh_order().await;
    assert_eq!(ids(&world.ok("/stories?sort=reads&limit=1").await), [last]);
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[tokio::test]
async fn cost_at_50000_stories() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    load(&mut conn, 50_000).await;
    world.refresh_order().await;
    analyze(&world).await;
    let small = "select count(*) from catalog.story_genres where genre_id = 30005";
    let small: i64 = sqlx::query_scalar(small)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert!(
        (1_500..2_000).contains(&small),
        "{small} stories in the small genre"
    );

    let all = Filter::default();
    #[rustfmt::skip]
    let filters = [
        all,
        Filter { genre: Some("acc-cha"), ..all },
        Filter { genre: Some(SMALL), ..all },
        Filter { tag: Some("nhan-nho"), ..all },
        Filter { genre: Some(SMALL), progress: Some("hiatus"), length: Some("long"), ..all },
        Filter { progress: Some("hiatus"), length: Some("long"), ..all },
    ];
    let mut faults = Vec::new();
    for sort in SORTS {
        for filter in filters {
            let path = filter.path(sort);
            let limit = Duration::from_millis(20);
            let mut time = Duration::MAX;
            // A slow test machine gets up to three attempts. The blocks below get one.
            for _ in 0..3 {
                let mut times = Vec::new();
                for _ in 0..9 {
                    let start = Instant::now();
                    world.ok(&path).await;
                    times.push(start.elapsed());
                }
                time = time.min(median(times));
                if time < limit {
                    break;
                }
            }
            println!("{path}: {time:?}");
            if time >= limit {
                faults.push(format!("{path}: {time:?}"));
            }
        }
    }

    // Page 100 costs what page 1 costs, and no large table is read as a whole.
    let (app, plans) = world.with_plans().await;
    for sort in SORTS {
        for filter in filters {
            let path = filter.path(sort);
            assert_eq!(get(&app, &path).await.status, 200);
            let cost = plans.taken();
            println!("{path}: {} blocks", cost.blocks);
            assert!(cost.blocks > 0, "{path}: no plan was reported");
            if !cost.whole.is_empty() {
                faults.push(format!("{path} reads as a whole: {:?}", cost.whole));
            }
        }
        for filter in &filters[..2] {
            let path = filter.path(sort);
            let mut cursor = String::new();
            let mut costs = Vec::new();
            let mut read = HashSet::new();
            for _ in 0..100 {
                let answer = get(&app, &format!("{path}{cursor}")).await;
                assert_eq!(answer.status, 200, "{answer:?}");
                costs.push(plans.taken().blocks);
                let page = answer.json();
                read.extend(ids(&page));
                cursor = format!("&cursor={}", next(&page).expect("100 pages"));
            }
            assert_eq!(read.len(), 2_000);
            // Neighbours smooth out how far apart the matching stories lie.
            let mean = |pages: &[u64]| pages.iter().sum::<u64>() as f64 / pages.len() as f64;
            let (first, last) = (mean(&costs[..5]), mean(&costs[95..]));
            println!("{path}: {first} blocks for page 1, {last} for page 100");
            if last > first * 1.5 {
                faults.push(format!(
                    "{path}: page 100 needs {last} blocks, page 1 {first}"
                ));
            }
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}
