//! The bookshelf: orders, pages, filters, the limit, and stories that are gone.
//!
//! PROTECTED: a module branch must not change this file.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::time::Duration;

use catalog::api::story_cards;
use kernel::text::normalize_vi;
use kernel::{StoryId, UserId};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::site::{Answer, FOUND, NO_STORY, NOW, SAVED, Site, Statements, ask, at, finish};

const FULL: (u16, &str) = (409, "library.full");
const BAD_CURSOR: (u16, &str) = (422, "pagination.bad_cursor");
const TITLES: [&str; 8] = [
    "Kiếm Tôn Vô Cực",
    "Kie\u{302}\u{301}m To\u{302}n Vo\u{302} Cu\u{31b}\u{323}c",
    "kiem lai",
    "Đấu Phá 100%",
    "🐉 Rồng",
    "<script>alert(1)</script>",
    "Ánh trăng",
    "Zổ",
];

/// One entry of the shelf, and what the test itself works out about it.
#[derive(Debug, Clone)]
struct Book {
    id: StoryId,
    title: &'static str,
    /// 0: the story is hidden.
    published: u32,
    chapter: Option<u32>,
    /// The chapters 1 to `marked` are marked as read.
    marked: u32,
    read_at: Option<OffsetDateTime>,
    added_at: OffsetDateTime,
    reading: bool,
    favorite: bool,
}

type Recent = (
    Reverse<Option<OffsetDateTime>>,
    Reverse<OffsetDateTime>,
    Reverse<uuid::Uuid>,
);

impl Book {
    fn number(n: u32) -> Self {
        let chapter = (n % 4 != 0).then_some(1 + n % 9);
        let minutes = |m: u32| NOW - time::Duration::minutes(i64::from(m));
        Self {
            id: StoryId::new(),
            title: TITLES[(n % 8) as usize],
            published: if n == 7 { 0 } else { 1 + n % 12 },
            chapter,
            marked: if n % 5 == 0 { n % 11 } else { 0 },
            read_at: chapter.map(|_| minutes(n % 50)),
            added_at: minutes(1_000 + n % 3),
            reading: n % 2 == 0,
            favorite: n % 7 == 0,
        }
    }

    fn by_recent(&self) -> Recent {
        (
            Reverse(self.read_at),
            Reverse(self.added_at),
            Reverse(self.id.as_uuid()),
        )
    }

    fn by_title(&self) -> (String, uuid::Uuid) {
        (normalize_vi(self.title), self.id.as_uuid())
    }

    /// Started and not at the end: what is left, the least first. Then all others.
    fn by_rest(&self) -> (u32, Recent) {
        let rest = match self.chapter {
            Some(chapter) if self.published > chapter => self.published - chapter,
            _ => u32::MAX,
        };
        (rest, self.by_recent())
    }

    /// The item without its `story`.
    fn item(&self) -> Value {
        let highest = self.marked.max(self.chapter.unwrap_or(0));
        json!({
            "storyId": self.id,
            "title": self.title,
            "inReading": self.reading,
            "isFavorite": self.favorite,
            "lastReadAt": self.read_at.map(kernel::Timestamp::from_offset),
            "chapterNumber": self.chapter,
            "paragraphId": self.chapter.map(|_| "p1"),
            "readCount": self.marked,
            "newChapters": self.published.saturating_sub(highest),
        })
    }

    fn row(&self) -> Value {
        let mut bits = [0_u8; 2];
        for chapter in 0..self.marked {
            bits[(chapter / 8) as usize] |= 1 << (chapter % 8);
        }
        json!({
            "id": self.id,
            "title": self.title,
            "published": self.published,
            "chapter": self.chapter,
            "marked": self.marked,
            "bits": format!("{:02x}{:02x}", bits[0], bits[1]),
            "read_at": self.read_at.map(kernel::Timestamp::from_offset),
            "added_at": kernel::Timestamp::from_offset(self.added_at),
            "reading": self.reading,
            "favorite": self.favorite,
        })
    }
}

/// Puts the books on the shelf of `who`, past the routes.
async fn stock(site: &Site, who: UserId, books: &[Book]) {
    let rows: Vec<Value> = books.iter().map(Book::row).collect();
    sqlx::query(
        "with book as (
             select * from jsonb_to_recordset($1) as b(id uuid, title text, published int,
                 chapter int, marked int, bits text, read_at timestamptz,
                 added_at timestamptz, reading bool, favorite bool)),
         story as (
             insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, last_chapter_at)
             select id, 'truyen-' || id, $2, title,
                 (case when published = 0 then 'hidden' else 'approved' end)::text
                     ::catalog.review_state,
                 greatest(published, 1), now() from book),
         entry as (
             insert into library.library_entries
                 (user_id, story_id, in_reading, is_favorite, added_at, last_read_at)
             select $3, id, reading, favorite, added_at, read_at from book),
         place as (
             insert into library.reading_progress
                 (user_id, story_id, chapter_number, paragraph_id, updated_at)
             select $3, id, chapter, 'p1', read_at from book where chapter is not null)
         insert into library.story_reads (user_id, story_id, read_bitmap)
         select $3, id, decode(bits, 'hex') from book where marked > 0",
    )
    .bind(json!(rows))
    .bind(site.author.as_uuid())
    .bind(who.as_uuid())
    .execute(&site.look)
    .await
    .expect("stock the shelf");
}

fn sorted<'a>(sort: &str, mut books: Vec<&'a Book>) -> Vec<&'a Book> {
    match sort {
        "title" => books.sort_by_key(|book| book.by_title()),
        "nearly_finished" => books.sort_by_key(|book| book.by_rest()),
        _ => books.sort_by_key(|book| book.by_recent()),
    }
    books
}

/// The list must be exactly these books in this order.
fn compare(query: &str, items: &[Value], books: &[&Book]) {
    assert_eq!(items.len(), books.len(), "{query}: how many");
    for (place, (item, book)) in items.iter().zip(books).enumerate() {
        let mut item = item.clone();
        let fields = item.as_object_mut().expect("an item");
        let story = fields.remove("story").expect("the field `story`");
        assert_eq!(item, book.item(), "{query}: place {place}");
        if book.published == 0 {
            assert!(story.is_null(), "{query}: a hidden story has no link");
            continue;
        }
        let shown = [&story["id"], &story["publishedChapterCount"]];
        assert_eq!(shown, [&json!(book.id), &json!(book.published)]);
    }
}

#[tokio::test]
async fn sorts_and_pages() {
    let site = Site::new().await;
    let who = UserId::new();
    let books: Vec<Book> = (0..2_000).map(Book::number).collect();
    stock(&site, who, &books).await;
    // Somebody else has read more of the same books.
    let other = UserId::new();
    sqlx::query(
        "with entry as (
             insert into library.library_entries (user_id, story_id, in_reading, is_favorite)
             select $1, story_id, true, true from library.library_entries)
         insert into library.story_reads (user_id, story_id, read_bitmap)
         select $1, story_id, '\\xffffff' from library.library_entries",
    )
    .bind(other.as_uuid())
    .execute(&site.look)
    .await
    .expect("the other reader");

    let all: Vec<&Book> = books.iter().collect();
    for sort in ["recent", "nearly_finished", "title"] {
        let query = format!("/me/library?sort={sort}&");
        let items = site.walk(who, &query).await;
        compare(&query, &items, &sorted(sort, all.clone()));
    }

    // Filters, alone and together; `recent` is the order that nobody asks for.
    for (query, sort, wanted) in [
        ("q=kiem", "title", 3),
        ("q=%20KI%E1%BA%BEM%20%20t%C3%B4n%20", "recent", 2),
        ("q=100%25", "nearly_finished", 1),
        ("q=%25", "recent", 1),
        ("q=_", "recent", 0),
        ("q=%20", "recent", 8),
    ] {
        let path = format!("/me/library?{query}&sort={sort}&");
        let items = site.walk(who, &path).await;
        assert_eq!(items.len(), wanted * 250, "{path}");
        let text = match query {
            "q=kiem" => "kiem",
            "q=100%25" | "q=%25" => "%",
            "q=_" => "_",
            "q=%20" => "",
            _ => "kiem ton",
        };
        let found = |book: &&Book| normalize_vi(book.title).contains(text);
        let books = all.iter().copied().filter(found).collect();
        compare(&path, &items, &sorted(sort, books));
    }
    let on_shelf: [(&str, fn(&Book) -> bool); 3] = [
        ("shelf=reading", |book| book.reading),
        ("shelf=favorite", |book| book.favorite),
        ("shelf=history", |book| book.read_at.is_some()),
    ];
    for (query, belongs) in on_shelf {
        let path = format!("/me/library?{query}&q=kiem&");
        let items = site.walk(who, &path).await;
        let found = |book: &&Book| belongs(book) && normalize_vi(book.title).contains("kiem");
        let books: Vec<&Book> = all.iter().copied().filter(found).collect();
        assert!(!books.is_empty(), "{path}");
        compare(&path, &items, &sorted("recent", books));
    }

    // The cost: a fresh look asks the catalog in groups of 100, the next one asks nobody.
    let path = format!("/me/library/{}", books[1].id);
    let mut favorite = books[1].favorite;
    let mut medians = Vec::new();
    for attempt in 0..3 {
        let mut times = Vec::new();
        for _ in 0..5 {
            favorite = !favorite;
            let body = json!({"isFavorite": favorite});
            let answer = site.send(who, "PUT", path.clone(), body).await;
            assert_eq!(answer.seen(), SAVED);
            let counter = if attempt == 0 {
                Some(Statements::count(&site).await)
            } else {
                None
            };
            let start = Instant::now();
            site.get(who, "/me/library?sort=title").await;
            times.push(start.elapsed());
            if let Some(counter) = counter {
                let taken = counter.taken();
                assert!((20..=65).contains(&taken), "{taken} statements");
                site.get(who, "/me/library?sort=recent").await;
                assert_eq!(counter.taken(), 0, "the shelf is kept for 30 s");
            }
        }
        times.sort();
        medians.push(times[2]);
        if times[2] < Duration::from_millis(60) {
            break;
        }
    }
    let best = medians.iter().min().expect("a median");
    assert!(*best < Duration::from_millis(60), "{medians:?}");
}

#[tokio::test]
async fn own_changes_show_at_once() {
    let site = Site::new().await;
    let (who, other) = (UserId::new(), UserId::new());
    let mut stories = Vec::new();
    for number in 0..7 {
        stories.push(site.story(&format!("Truyện {number}"), 9).await);
    }
    let ids = |page: &Value| -> Vec<Value> {
        let items = page["items"].as_array().expect("items");
        items.iter().map(|item| item["storyId"].clone()).collect()
    };
    let flags = |item: &Value| {
        let flag = |name: &str| item[name].as_bool();
        (flag("inReading"), flag("isFavorite"))
    };
    let recent = "/me/library/recent";
    for path in [recent, "/me/library"] {
        assert_eq!(site.get(who, path).await["items"], json!([]), "{path}");
    }
    site.put(other, &stories[0], json!({"isFavorite": true}))
        .await;

    // Each look comes right after the change and sees it.
    site.put(who, &stories[0], json!({"inReading": true})).await;
    let page = site.get(who, "/me/library").await;
    assert_eq!(ids(&page), [json!(stories[0].id)]);
    let item = &page["items"][0];
    assert_eq!(flags(item), (Some(true), Some(false)));
    assert!(item["lastReadAt"].is_null() && item["chapterNumber"].is_null());
    assert_eq!(site.get(who, recent).await["items"], json!([]), "unread");
    for (place, story) in (0..).zip(&stories) {
        site.read(who, story, 2, place - 100).await;
        let page = site.get(who, recent).await;
        assert_eq!(ids(&page)[0], json!(story.id));
        assert!(ids(&page).len() <= 5);
    }
    let newest: Vec<Value> = stories.iter().rev().take(5).map(|s| json!(s.id)).collect();
    assert_eq!(ids(&site.get(who, recent).await), newest);
    let item = site.get(who, recent).await["items"][0].clone();
    assert_eq!(item["lastReadAt"], at(-94));
    assert_eq!(item["chapterNumber"], 2);
    assert_eq!(item["newChapters"], 7);
    assert_eq!(flags(&item), (Some(false), Some(false)));

    // A flag that the request leaves out stays.
    site.put(who, &stories[0], json!({"isFavorite": true}))
        .await;
    site.put(who, &stories[0], json!({})).await;
    let page = site.get(who, "/me/library?shelf=reading").await;
    assert_eq!(ids(&page), [json!(stories[0].id)]);
    assert_eq!(page["items"][0]["isFavorite"], true);
    site.put(who, &stories[0], json!({"inReading": false}))
        .await;
    let page = site.get(who, "/me/library?shelf=reading").await;
    assert_eq!(page["items"], json!([]));
    let page = site.get(who, "/me/library?shelf=favorite").await;
    assert_eq!(ids(&page), [json!(stories[0].id)]);

    // Taken away, twice. The place in the story stays, and comes back with the entry.
    let path = format!("/me/library/{}", stories[6].id);
    for _ in 0..2 {
        let answer = site.send(who, "DELETE", path.clone(), Value::Null).await;
        assert_eq!((answer.status, answer.text.as_str()), (204, ""));
        assert_eq!(ids(&site.get(who, recent).await)[0], json!(stories[5].id));
        assert_eq!(ids(&site.get(who, "/me/library").await).len(), 6);
    }
    site.put(who, &stories[6], json!({"isFavorite": true}))
        .await;
    let item = site.get(who, recent).await["items"][0].clone();
    assert_eq!(item["storyId"], json!(stories[6].id));
    assert_eq!(item["lastReadAt"], at(-94));
    assert_eq!(item["chapterNumber"], 2);

    // An entry without a flag and without a place is none.
    let extra = site.story("Thêm", 1).await;
    site.put(who, &extra, json!({})).await;
    let none = json!({"inReading": false, "isFavorite": false});
    site.put(who, &extra, none).await;
    assert_eq!(ids(&site.get(who, "/me/library").await).len(), 7);
    site.put(who, &extra, json!({"inReading": true})).await;
    assert_eq!(ids(&site.get(who, "/me/library").await).len(), 8);
    site.put(who, &extra, json!({"inReading": false})).await;
    assert_eq!(ids(&site.get(who, "/me/library").await).len(), 7);

    // Nobody else has noticed anything.
    let page = site.get(other, "/me/library").await;
    assert_eq!(ids(&page), [json!(stories[0].id)]);
    assert_eq!(page["items"][0]["isFavorite"], true);
    assert!(page["items"][0]["chapterNumber"].is_null());
    site.send(other, "DELETE", path, Value::Null).await;
    assert_eq!(ids(&site.get(who, recent).await)[0], json!(stories[6].id));
}

#[tokio::test]
async fn hidden_story_has_no_link() {
    let site = Site::new().await;
    let who = UserId::new();
    let story = site.story("Kiếm 🐉 <script>", 9).await;
    site.read(who, &story, 2, -5).await;
    let card = story_cards(&mut *site.conn().await, &[story.id])
        .await
        .expect("a card");
    let open = json!({
        "storyId": story.id,
        "title": "Kiếm 🐉 <script>",
        "story": card[0],
        "inReading": true,
        "isFavorite": false,
        "lastReadAt": at(-5),
        "chapterNumber": 2,
        "paragraphId": "p1",
        "readCount": 0,
        "newChapters": 7,
    });
    site.put(who, &story, json!({"inReading": true})).await;
    assert_eq!(site.get(who, "/me/library").await["items"], json!([open]));

    let mut closed = open.clone();
    closed["story"] = Value::Null;
    closed["newChapters"] = json!(0);
    let extra = site.story("Khác", 1).await;
    for (close, reopen) in [
        ("review_state = 'hidden'", "review_state = 'approved'"),
        ("deleted_at = now()", "deleted_at = null"),
        ("published_chapter_count = 0", "published_chapter_count = 9"),
    ] {
        // An own change, so that the next look is a fresh one.
        site.change(&story, close).await;
        site.put(who, &extra, json!({"isFavorite": true})).await;
        for path in ["/me/library?q=kiem", "/me/library/recent"] {
            let items = site.get(who, path).await["items"].clone();
            assert_eq!(items, json!([closed]), "{path}: {close}");
        }
        site.change(&story, reopen).await;
        site.put(who, &extra, json!({"isFavorite": false})).await;
        let items = site.get(who, "/me/library").await["items"].clone();
        assert_eq!(items, json!([open]), "{reopen}");
    }

    // Nobody can put a closed story on a shelf, or learn that it exists. An entry from
    // before can be taken away.
    let before = site.picture().await;
    let mut answers = Vec::new();
    for (what, id) in site.closed_stories().await {
        let path = format!("/me/library/{id}");
        let body = json!({"inReading": true});
        let answer = site.send(who, "PUT", path.clone(), body).await;
        assert_eq!(answer.seen(), NO_STORY, "{what}");
        answers.push(answer);
        let gone = site.send(who, "DELETE", path, Value::Null).await;
        assert_eq!(gone.seen(), SAVED, "{what}");
    }
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
    assert_eq!(site.picture().await, before, "nothing may change");
    site.change(&story, "review_state = 'hidden'").await;
    let path = format!("/me/library/{}", story.id);
    let body = json!({"isFavorite": true});
    let answer = site.send(who, "PUT", path.clone(), body).await;
    assert_eq!(answer, answers[0], "also for an entry from before");
    let gone = site.send(who, "DELETE", path, Value::Null).await;
    assert_eq!(gone.seen(), SAVED);
    assert_eq!(site.get(who, "/me/library").await["items"], json!([]));
}

#[tokio::test]
async fn limit_of_entries() {
    let site = Site::new().await;
    let who = UserId::new();
    let books: Vec<Book> = (0..1_999).map(Book::number).collect();
    stock(&site, who, &books).await;
    let mut stories = Vec::new();
    for number in 0..5 {
        stories.push(site.story(&format!("Mới {number}"), 3).await);
    }
    let count = format!("select count(*) from library.library_entries where user_id = '{who}'");

    // Five requests for the last place; all have counted before one is stored.
    let gate = site.close_gate("library.library_entries").await;
    let mut running: JoinSet<Answer> = JoinSet::new();
    for story in &stories {
        let path = format!("/me/library/{}", story.id);
        let body = json!({"inReading": true});
        running.spawn(ask(site.app.clone(), Some(who), "PUT", path, body));
    }
    site.waiting(5).await;
    gate.open().await;
    let answers = finish(running).await;
    let seen: Vec<(u16, &str)> = answers.iter().map(Answer::seen).collect();
    assert_eq!(seen, [SAVED, FULL, FULL, FULL, FULL]);
    assert_eq!(site.number(&count).await, 2_000);

    // A full shelf can still be changed, and reading goes on, but without a new entry.
    let path = format!("/me/library/{}", books[1].id);
    let body = json!({"isFavorite": true});
    let answer = site.send(who, "PUT", path.clone(), body).await;
    assert_eq!(answer.seen(), SAVED);
    let extra = site.story("Đọc tiếp", 3).await;
    site.read(who, &extra, 2, -3).await;
    let item = json!({"storyId": stories[0].id, "chapterNumber": 3, "at": at(-4)});
    let merge = json!({"items": [item]});
    let answer = site.send(who, "POST", "/me/progress/merge", merge).await;
    assert_eq!(answer.seen(), FOUND);
    assert_eq!(site.number(&count).await, 2_000);
    let saved = format!(
        "select count(*) from library.reading_progress
         where user_id = '{who}' and story_id in ('{}', '{}')",
        extra.id, stories[0].id
    );
    assert_eq!(site.number(&saved).await, 2, "the place is saved");

    // The limit belongs to one person, and a free place can be used again.
    site.put(UserId::new(), &extra, json!({"inReading": true}))
        .await;
    let gone = site.send(who, "DELETE", path, Value::Null).await;
    assert_eq!(gone.seen(), SAVED);
    site.put(who, &extra, json!({"inReading": true})).await;
    assert_eq!(site.number(&count).await, 2_000);

    // A merge fills the shelf up to the limit, never past it.
    let mai = UserId::new();
    let books: Vec<Book> = (0..1_998).map(Book::number).collect();
    stock(&site, mai, &books).await;
    let items: Vec<Value> = stories
        .iter()
        .map(|s| json!({"storyId": s.id, "chapterNumber": 1, "at": at(-4)}))
        .collect();
    let merge = json!({"items": items});
    let answer = site.send(mai, "POST", "/me/progress/merge", merge).await;
    assert_eq!(answer.body, json!({"skipped": []}));
    let count = count.replace(&who.to_string(), &mai.to_string());
    assert_eq!(site.number(&count).await, 2_000);
}

#[tokio::test]
async fn cursor_and_parameters() {
    let site = Site::new().await;
    let who = UserId::new();
    let books: Vec<Book> = (0..60).map(Book::number).collect();
    stock(&site, who, &books).await;

    for sort in ["recent", "nearly_finished", "title"] {
        let query = format!("/me/library?sort={sort}");
        let before = site.walk(who, &format!("{query}&")).await;
        let page = site.get(who, query.clone()).await;
        let cursor = page["nextCursor"].as_str().expect("a next page").to_owned();
        // The last one of the page goes away, and one before it: nothing is left out.
        for place in [3, 19] {
            let id = before[place]["storyId"].as_str().expect("an id");
            let path = format!("/me/library/{id}");
            let gone = site.send(who, "DELETE", path, Value::Null).await;
            assert_eq!(gone.seen(), SAVED);
        }
        let next = site.get(who, format!("{query}&cursor={cursor}")).await;
        assert_eq!(next["items"].as_array().expect("items")[..], before[20..40]);

        // A cursor belongs to its question.
        for other in [
            "sort=title&shelf=history",
            "sort=recent&q=kiem",
            "shelf=reading",
        ] {
            let path = format!("/me/library?{other}&cursor={cursor}");
            let answer = site.send(who, "GET", path, Value::Null).await;
            assert_eq!(answer.seen(), BAD_CURSOR, "{sort}: {other}");
        }
    }
    let page = site.get(who, "/me/library?sort=title").await;
    let cursor = page["nextCursor"].as_str().expect("a next page");
    for query in [
        format!("sort=nearly_finished&cursor={cursor}"),
        "cursor=".to_owned(),
        "cursor=x".to_owned(),
        "cursor=bnVsbA".to_owned(),
    ] {
        let path = format!("/me/library?{query}");
        let answer = site.send(who, "GET", path, Value::Null).await;
        assert_eq!(answer.seen(), BAD_CURSOR, "{query}");
    }

    // 100 characters, not bytes.
    let (fits, long) = ("%E1%BA%BF".repeat(100), "%E1%BA%BF".repeat(101));
    let page = site.get(who, format!("/me/library?q={fits}")).await;
    assert_eq!(page, json!({"items": [], "nextCursor": null}));
    for (query, fields) in [
        (format!("q={long}"), json!({"q": "too_long"})),
        ("sort=newest".to_owned(), json!({"sort": "invalid"})),
        ("sort=".to_owned(), json!({"sort": "invalid"})),
        ("shelf=Reading".to_owned(), json!({"shelf": "invalid"})),
        (
            format!("shelf=all&sort=x&q={long}&cursor=x"),
            json!({"q": "too_long", "shelf": "invalid", "sort": "invalid"}),
        ),
    ] {
        let path = format!("/me/library?{query}");
        site.send(who, "GET", path, Value::Null)
            .await
            .blames(fields);
    }

    // The same item for everybody who asks: no field is missing when it is empty.
    let page = site.get(who, "/me/library").await;
    let names = |item: &Value| -> BTreeSet<String> {
        item.as_object().expect("an item").keys().cloned().collect()
    };
    let items = page["items"].as_array().expect("items");
    assert!(items.iter().all(|item| names(item) == names(&items[0])));
    assert_eq!(names(&items[0]).len(), 10);
}
