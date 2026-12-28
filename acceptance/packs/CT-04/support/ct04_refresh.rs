//! Part `refresh`: which pages a change refreshes, how often and when.
//!
//! PROTECTED: a module branch must not change this file.

use catalog::api::events::ChapterPublishedV1;
use catalog::api::{ContentRef, hide, restore, takedown};
use kernel::{ChapterId, MediaId, StoryId, Timestamp, UserId};
use media::api::events::MediaProcessedV1;
use platform::jobs::{LANES, Lane};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::support::{
    REFRESH, Run, Story, StoryChanged, World, a_run, an, author, cover, genres, ha, picture, story,
    tag, tags,
};

const REASON: &str = "Vi phạm quy định đăng truyện";
/// The second refresh comes so many seconds after the first one.
const AGAIN: Duration = Duration::seconds(15);

/// One story with everything that a page can depend on.
struct Shop {
    world: World,
    author: UserId,
    /// Chapters 1, 2 and 4 are published, 3 is hidden, 5 is a draft.
    story: Story,
    tags: [Uuid; 3],
}

const SLUG: &str = "kiem-ton";
/// Every merged job that was ever asked for.
const MERGED: &str = "select count(*) from platform.jobs where dedupe_key like 'merged:%'";
const OLD_SLUGS: [&str; 2] = ["kiem-cu", "kiem-cu-hon"];
const TAG_SLUGS: [&str; 3] = ["trong-sinh", "bao-thu", "he-thong"];

impl Shop {
    /// The story is in the genres 1 and 2 and has the tags 0 and 1.
    async fn new() -> Self {
        let world = World::new().await;
        let mut conn = world.conn().await;
        let chi = author(&mut conn, "chi", "Mộc Lan").await;
        let states = ["published", "published", "hidden", "published", "draft"];
        let made = story(&mut conn, chi, "Kiếm Tôn", "approved", &states).await;
        for old in OLD_SLUGS {
            sqlx::query("insert into catalog.story_slug_history values ($1::citext, $2)")
                .bind(old)
                .bind(made.id.as_uuid())
                .execute(&mut *conn)
                .await
                .expect("an old address");
        }
        let words = [
            tag(&mut conn, "Trọng Sinh").await,
            tag(&mut conn, "Báo Thù").await,
            tag(&mut conn, "Hệ Thống").await,
        ];
        genres(&mut conn, made.id, &[3]).await;
        genres(&mut conn, made.id, &[1, 2]).await;
        tags(&mut conn, made.id, &words[..2]).await;
        // Another story of the same author and genre: its pages never change here.
        let other = story(&mut conn, chi, "Đao Khách", "approved", &["published"]).await;
        genres(&mut conn, other.id, &[1]).await;
        drop(conn);
        Self {
            world,
            author: chi,
            story: made,
            tags: words,
        }
    }

    fn changed(&self, change: &str) -> StoryChanged {
        StoryChanged {
            story_id: self.story.id.as_uuid(),
            change: change.to_owned(),
            ..StoryChanged::default()
        }
    }

    /// The table of tags and paths, row `Chapter`: `number` and its published neighbours.
    fn chapter(&self, number: usize, neighbours: &[usize]) -> Run {
        let id = self.story.id;
        let mut names = vec![
            format!("story:{id}"),
            "home".to_owned(),
            "latest".to_owned(),
        ];
        let mut paths = vec!["/".to_owned(), format!("/truyen/{SLUG}")];
        for n in neighbours.iter().chain([&number]) {
            names.push(format!("chapter:{}", self.story.chapters[n - 1]));
            paths.push(format!("/truyen/{SLUG}/chuong-{n}"));
        }
        a_run(&names, &paths)
    }

    /// Row `Story`.
    fn story(&self) -> Run {
        let tag = format!("story:{}", self.story.id);
        let paths = [format!("/truyen/{SLUG}"), "/tac-gia/chi".to_owned()];
        a_run(&[tag], &paths)
    }

    /// Row `StoryAll`: the home page, the address of today and every old one.
    fn story_all(&self) -> Run {
        let id = self.story.id;
        let names = [
            format!("story:{id}"),
            format!("story-chapters:{id}"),
            "home".to_owned(),
            "latest".to_owned(),
        ];
        let mut paths = vec!["/".to_owned()];
        for slug in [SLUG, OLD_SLUGS[0], OLD_SLUGS[1]] {
            paths.push(format!("/truyen/{slug}"));
            for number in [1, 2, 4] {
                paths.push(format!("/truyen/{slug}/chuong-{number}"));
            }
        }
        a_run(&names, &paths)
    }

    /// Row `Genre`.
    fn genre(&self, id: i16) -> Run {
        a_run(&[format!("genre:{id}")], &[format!("/the-loai/loai-{id}")])
    }

    /// Row `Tag`.
    fn tag(&self, place: usize) -> Run {
        let tag = format!("tag:{}", self.tags[place]);
        a_run(&[tag], &[format!("/tag/{}", TAG_SLUGS[place])])
    }

    /// Row `Author`: no cache tag names an author.
    fn author(&self) -> Run {
        a_run(&[""; 0], &["/tac-gia/chi"])
    }

    /// Title, address, visibility and review state.
    fn everywhere(&self) -> Vec<Run> {
        vec![
            self.story_all(),
            self.author(),
            self.genre(1),
            self.genre(2),
            self.tag(0),
            self.tag(1),
        ]
    }

    /// Exactly these runs, once at once and once more after 15 s.
    async fn refreshes(&self, what: &str, mut expected: Vec<Run>) {
        expected.sort();
        assert_eq!(self.world.both_refreshes(what).await, expected, "{what}");
    }

    async fn event(&self, what: &str, event: &StoryChanged, expected: Vec<Run>) {
        self.world.emit(event).await;
        self.refreshes(what, expected).await;
    }
}

#[tokio::test]
async fn affected_table() {
    let shop = Shop::new().await;
    let world = &shop.world;

    // A chapter: the first, a middle and the last one. Chapter 3 is hidden.
    for (number, neighbours) in [(1, &[2][..]), (2, &[1, 4]), (4, &[2])] {
        let run = shop.chapter(number, neighbours);
        let id = shop.story.chapters[number - 1];
        let edited = StoryChanged {
            chapter_id: Some(id.as_uuid()),
            ..shop.changed("chapter")
        };
        let what = format!("chapter {number} is edited");
        shop.event(&what, &edited, vec![run.clone()]).await;

        let published = ChapterPublishedV1 {
            story_id: shop.story.id,
            chapter_id: id,
            number: u32::try_from(number).unwrap(),
            author_id: shop.author,
        };
        let asked = world.number(MERGED).await;
        world.emit(&published).await;
        let what = format!("chapter {number} is published");
        shop.refreshes(&what, vec![run.clone()]).await;
        // The first refresh after a publish stays with the job of M0-18.
        assert_eq!(world.number(MERGED).await, asked, "{what}");

        let mut conn = world.conn().await;
        let target = ContentRef::Chapter(id);
        hide(&mut conn, &ha(), target, REASON).await.expect("hide");
        drop(conn);
        shop.refreshes(&format!("{number} is hidden"), vec![run.clone()])
            .await;
        let mut conn = world.conn().await;
        restore(&mut conn, &ha(), target).await.expect("restore");
        drop(conn);
        shop.refreshes(&format!("{number} is back"), vec![run])
            .await;
    }

    // Cover, synopsis, progress, milestones.
    shop.event("card", &shop.changed("card"), vec![shop.story()])
        .await;

    // Title, address, visibility and review state.
    for change in ["title", "slug", "visibility"] {
        let event = shop.changed(change);
        shop.event(change, &event, shop.everywhere()).await;
    }
    let target = ContentRef::Story(shop.story.id);
    for down in ["hide", "takedown"] {
        let mut conn = world.conn().await;
        let done = match down {
            "hide" => hide(&mut conn, &ha(), target, REASON).await,
            _ => takedown(&mut conn, &an(), target, REASON).await.map(|_| ()),
        };
        done.unwrap_or_else(|e| panic!("{down}: {e:?}"));
        drop(conn);
        shop.refreshes(down, shop.everywhere()).await;
        let gone = world.site.page(&format!("/truyen/{SLUG}/chuong-4"));
        assert_eq!(gone, Some(None), "{down}: the last chapter is gone");
        let mut conn = world.conn().await;
        restore(&mut conn, &an(), target).await.expect("restore");
        drop(conn);
        shop.refreshes("restore", shop.everywhere()).await;
        let back = world.site.page(&format!("/truyen/{SLUG}/chuong-4"));
        assert!(matches!(back, Some(Some(_))), "{down}: it is back");
    }

    // Genres 1, 2 become 2, 3 and the tags 0, 1 become 1, 2: old and new ones.
    let mut conn = world.conn().await;
    genres(&mut conn, shop.story.id, &[2, 3]).await;
    tags(&mut conn, shop.story.id, &shop.tags[1..]).await;
    drop(conn);
    let lists = StoryChanged {
        old_genre_ids: vec![1, 2],
        old_tag_ids: shop.tags[..2].to_vec(),
        ..shop.changed("lists")
    };
    let mut expected = vec![shop.story()];
    expected.extend([1, 2, 3].map(|id| shop.genre(id)));
    expected.extend([0, 1, 2].map(|place| shop.tag(place)));
    shop.event("lists", &lists, expected).await;
    // All of them are taken away.
    let mut conn = world.conn().await;
    genres(&mut conn, shop.story.id, &[]).await;
    tags(&mut conn, shop.story.id, &[]).await;
    drop(conn);
    let lists = StoryChanged {
        old_genre_ids: vec![2, 3],
        old_tag_ids: vec![shop.tags[2]],
        ..shop.changed("lists")
    };
    let expected = vec![shop.story(), shop.genre(2), shop.genre(3), shop.tag(2)];
    shop.event("the last list", &lists, expected).await;
}

#[tokio::test]
async fn cover_is_processed() {
    let shop = Shop::new().await;
    let world = &shop.world;
    let mut conn = world.conn().await;
    let id = picture(&mut conn, shop.author, 7).await;
    let unused = picture(&mut conn, shop.author, 8).await;
    cover(&mut conn, shop.author, shop.story.id, id).await;
    drop(conn);
    for (id, expected) in [(unused, vec![]), (id, vec![shop.story()])] {
        let event = MediaProcessedV1 {
            media_id: MediaId::from_uuid(id),
            owner_id: shop.author,
            state: "ready".to_owned(),
        };
        world.emit(&event).await;
        let runs = world.both_refreshes("a picture is ready").await;
        assert_eq!(runs, expected);
    }
}

/// An author without an account has no page, and a chapter that is gone leaves no error.
#[tokio::test]
async fn nothing_to_refresh() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let nobody = UserId::new();
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, 'Vô Danh')")
        .bind(nobody.as_uuid())
        .execute(&mut *conn)
        .await
        .unwrap();
    let made = story(&mut conn, nobody, "Kiếm Tôn", "approved", &["published"]).await;
    drop(conn);
    let changed = |change: &str, story: Uuid, chapter: Option<Uuid>| StoryChanged {
        story_id: story,
        change: change.to_owned(),
        chapter_id: chapter,
        ..StoryChanged::default()
    };
    world.emit(&changed("card", made.id.as_uuid(), None)).await;
    let page = a_run(&[format!("story:{}", made.id)], &["/truyen/kiem-ton"]);
    assert_eq!(world.both_refreshes("no account").await, [page]);
    // The purge has removed the rows. The jobs still come to an end.
    let gone = Uuid::now_v7();
    for change in ["card", "title", "chapter"] {
        let chapter = (change == "chapter").then_some(gone);
        world.emit(&changed(change, gone, chapter)).await;
        world.both_refreshes(change).await;
    }
}

/// `count` published chapters, one word each.
async fn long_story(conn: &mut PgConnection, title: &str, count: i32) -> Story {
    let chi = author(conn, &kernel::slugify(title), title).await;
    let made = story(conn, chi, title, "approved", &[]).await;
    sqlx::query(
        "insert into catalog.chapters (id, story_id, number, title, state, published_at, word_count)
         select gen_random_uuid(), $1, n, 'Chương ' || n, 'published', now(), 1
         from generate_series(1, $2) n",
    )
    .bind(made.id.as_uuid())
    .bind(count)
    .execute(&mut *conn)
    .await
    .expect("many chapters");
    crate::support::count_again(conn, made.id).await;
    made
}

#[tokio::test]
async fn long_story_in_three_jobs() {
    let world = World::new().await;
    // The home page and the page of the story itself are paths too.
    for (chapters, sizes) in [(198, &[200][..]), (199, &[200, 1]), (448, &[200, 200, 50])] {
        let mut conn = world.conn().await;
        let made = long_story(&mut conn, &format!("Truyện dài {chapters}"), chapters).await;
        drop(conn);
        let mut expected = vec!["/".to_owned(), format!("/truyen/{}", made.slug)];
        expected.extend((1..=chapters).map(|n| format!("/truyen/{}/chuong-{n}", made.slug)));
        expected.sort();
        let event = StoryChanged {
            story_id: made.id.as_uuid(),
            change: "title".to_owned(),
            ..StoryChanged::default()
        };
        world.emit(&event).await;
        for turn in ["first", "second"] {
            let what = format!("{chapters} chapters, {turn} refresh");
            world.work().await;
            let mut runs = world.site.runs_in_order();
            // The page of the author is a scope of its own.
            runs.retain(|run| !run.paths.iter().any(|path| path.starts_with("/tac-gia/")));
            let found: Vec<usize> = runs.iter().map(|run| run.paths.len()).collect();
            assert_eq!(found, sizes, "{what}");
            let tagged: Vec<usize> = runs.iter().map(|run| run.tags.len()).collect();
            assert_eq!(tagged[0], 4, "{what}: {:?}", runs[0].tags);
            assert!(tagged[1..].iter().all(|n| *n == 0), "{what}: {tagged:?}");
            let mut paths: Vec<String> = runs.into_iter().flat_map(|run| run.paths).collect();
            paths.sort();
            assert_eq!(paths, expected, "{what}: none lost, none twice");
            let scope = format!("story-all:{}", made.id);
            let planned = world.seconds().await;
            let planned = planned.iter().filter(|row| row.scope == scope).count();
            assert_eq!(planned, usize::from(turn == "first"), "{what}");
            world.seconds_are_due(i64::MAX).await;
        }
    }
}

/// A worker is lost after its run, before it could report the end. The job runs again, and
/// the rest of the paths, which still waits, is not planned a second time.
#[tokio::test]
async fn repeated_job_plans_the_rest_once() {
    const REST: &str = "select count(*) from platform.jobs
        where dedupe_key like 'next:%' and finished_at is null";
    let world = World::new().await;
    let mut conn = world.conn().await;
    let made = long_story(&mut conn, "Truyện dài", 448).await;
    drop(conn);
    // The rest of the paths waits, so the first job can run twice before it.
    world
        .run(
            "create function platform.later() returns trigger language plpgsql as
             $$ begin new.run_at = now() + interval '1 day'; return new; end $$;
             create trigger later before insert on platform.jobs for each row
             when (new.dedupe_key like 'next:%') execute function platform.later()",
        )
        .await;
    let event = StoryChanged {
        story_id: made.id.as_uuid(),
        change: "title".to_owned(),
        ..StoryChanged::default()
    };
    world.emit(&event).await;
    world.work().await;
    assert_eq!(world.number(REST).await, 1, "the rest waits");
    let lost = format!(
        "update platform.jobs set finished_at = null, locked_by = null, locked_until = null,
             run_at = now() where kind = '{REFRESH}' and dedupe_key like '%story-all:%'
             and dedupe_key like 'merged:%'"
    );
    world.run(&lost).await;
    world.work().await;
    assert_eq!(world.number(REST).await, 1, "the rest waits once");
    let first = world.site.runs();
    let twice = first.iter().filter(|run| run.paths.len() == 200).count();
    assert_eq!(twice, 2, "the first job ran twice: {}", first.len());

    world.run("drop trigger later on platform.jobs").await;
    // Seconds later the rest runs. It belongs to the same refresh and plans no other one.
    world.time_goes_by(5).await;
    let planned = world.seconds().await;
    let rest = "update platform.jobs set run_at = now()
                where dedupe_key like 'next:%' and finished_at is null";
    world.run(rest).await;
    world.work().await;
    let sizes: Vec<usize> = world
        .site
        .runs()
        .iter()
        .map(|run| run.paths.len())
        .collect();
    assert_eq!(
        sizes.iter().sum::<usize>(),
        250,
        "the rest, once: {sizes:?}"
    );
    assert_eq!(world.seconds().await, planned, "no more second refreshes");
}

fn now() -> OffsetDateTime {
    Timestamp::now().as_offset()
}

fn edited(story: StoryId, chapter: ChapterId) -> StoryChanged {
    StoryChanged {
        story_id: story.as_uuid(),
        change: "chapter".to_owned(),
        chapter_id: Some(chapter.as_uuid()),
        ..StoryChanged::default()
    }
}

/// The run plans the second refresh in a transaction of its own, before it calls the
/// website. It keeps no connection meanwhile, and an error costs nothing but a repeat.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_refresh_is_planned_first() {
    let world = World::watching_the_pool().await;
    let mut conn = world.conn().await;
    let chi = author(&mut conn, "chi", "Mộc Lan").await;
    let states = ["published", "published"];
    let made = story(&mut conn, chi, "Kiếm Tôn", "approved", &states).await;
    drop(conn);
    let scope = format!("chapter:{}", made.chapters[0]);
    world.emit(&edited(made.id, made.chapters[0])).await;
    world.site.down(true);
    let before = now();
    world.work().await;
    let after = now();
    world.site.down(false);
    let planned = world.site.planned();
    assert_eq!(planned[0], 1, "planned before the first call");
    assert_eq!(world.site.runs(), [], "the website was down");
    let waiting = world.seconds().await;
    let row = &waiting[0];
    assert_eq!(row.scope, scope);
    assert_eq!(row.run_at.unix_timestamp(), row.second, "{row:?}");
    assert_eq!(row.run_at.nanosecond(), 0, "whole seconds: {row:?}");
    let allowed = before + AGAIN..after + AGAIN + Duration::SECOND;
    assert!(allowed.contains(&row.run_at), "{row:?}, not in {allowed:?}");
    assert_eq!(world.merged().await, 1, "the job is tried again");

    // The repeat may plan another one. That is harmless.
    world.time_goes_by(2).await;
    let due = "update platform.jobs set run_at = now()
               where finished_at is null and dedupe_key like 'merged:%'";
    world.run(due).await;
    world.work().await;
    assert_eq!(world.site.runs().len(), 1, "the first refresh");
    assert_eq!(world.merged().await, 0);
    let waiting = world.seconds().await.len();
    assert!((1..=3).contains(&waiting), "{waiting}");
    world.seconds_are_due(i64::MAX).await;
    world.work().await;
    assert_eq!(world.site.runs().len(), waiting, "the second refreshes");
    assert_eq!(world.seconds().await, [], "and they plan nothing");
    let idle = world.site.idle();
    assert!(idle.len() >= 5 && idle.iter().all(|idle| *idle), "{idle:?}");
}

/// The answer of the website that each page may give.
#[tokio::test]
async fn failed_page_is_tried_again() {
    let shop = Shop::new().await;
    let world = &shop.world;
    let story = format!("/truyen/{SLUG}");
    let chapter = format!("/truyen/{SLUG}/chuong-2");
    let old = format!("/truyen/{}", OLD_SLUGS[0]);
    let (home, author) = ("/".to_owned(), "/tac-gia/chi".to_owned());
    let genre = "/the-loai/loai-1".to_owned();
    let second = edited(shop.story.id, shop.story.chapters[1]);
    let (card, title) = (shop.changed("card"), shop.changed("title"));

    // A page that readers may see has to come: 404 and 410 are errors too, and only an old
    // address may lead somewhere else.
    for (event, page, bad) in [
        (&second, &chapter, &[0, 308, 404, 410, 500, 503][..]),
        (&card, &story, &[301, 308, 404, 410, 500]),
        (&title, &story, &[301, 308, 404, 410, 500]),
        (&title, &old, &[404, 410, 500]),
        (&title, &home, &[404, 500]),
        (&title, &author, &[404, 500]),
        (&title, &genre, &[404, 500]),
    ] {
        for status in bad {
            let what = format!("{} is changed, {page}", event.change);
            tried_again(world, event, page, *status, &what).await;
        }
    }
    for status in [301, 308] {
        fine(world, &title, &old, status, "an old address").await;
    }

    // A page that has to be gone may say 404 or 410, and nothing else.
    let mut conn = world.conn().await;
    let target = ContentRef::Story(shop.story.id);
    hide(&mut conn, &ha(), target, REASON).await.expect("hide");
    drop(conn);
    world.work().await;
    assert_eq!(world.number(FAILED).await, 0, "hidden: 410 everywhere");
    for (event, page) in [
        (&second, &chapter),
        (&card, &story),
        (&title, &story),
        (&title, &chapter),
        (&title, &old),
    ] {
        let what = format!("hidden, {} is changed, {page}", event.change);
        for status in [404, 410] {
            fine(world, event, page, status, &what).await;
        }
        tried_again(world, event, page, 500, &what).await;
    }
    tried_again(world, &title, &home, 404, "the home page stays").await;
}

/// First refreshes that the worker has tried without success.
const FAILED: &str = "select count(*) from platform.jobs where attempts > 0
    and finished_at is null and dedupe_key like 'merged:%'";

async fn fine(world: &World, event: &StoryChanged, page: &str, status: u16, what: &str) {
    world.site.answer(page, Some(status));
    world.emit(event).await;
    world.work().await;
    assert_eq!(world.number(FAILED).await, 0, "{what}: {status} is fine");
    world.site.answer(page, None);
    everything_is_due(world).await;
}

async fn tried_again(world: &World, event: &StoryChanged, page: &str, status: u16, what: &str) {
    world.site.answer(page, Some(status));
    world.emit(event).await;
    world.work().await;
    assert_eq!(
        world.number(FAILED).await,
        1,
        "{what}: {status} is an error"
    );
    world.site.answer(page, None);
    everything_is_due(world).await;
    assert_eq!(world.number(FAILED).await, 0, "{what}: now it is done");
}

async fn everything_is_due(world: &World) {
    let due = "update platform.jobs set run_at = now() where finished_at is null";
    world.run(due).await;
    world.work().await;
}

async fn new_title(world: &World, chapter: ChapterId, title: &str) {
    sqlx::query("update catalog.chapters set title = $2 where id = $1")
        .bind(chapter.as_uuid())
        .bind(title)
        .execute(world.t.db.pool())
        .await
        .expect("a new title");
}

#[tokio::test]
async fn slow_build_is_replaced() {
    let shop = Shop::new().await;
    let world = &shop.world;
    let chapter = shop.story.chapters[1];
    let page = format!("/truyen/{SLUG}/chuong-2");
    let target = ContentRef::Chapter(chapter);

    // A reader opens the page. While it is built, the chapter is hidden.
    world.site.hold(&page).await;
    let mut conn = world.conn().await;
    let before = now();
    hide(&mut conn, &ha(), target, REASON).await.expect("hide");
    let commit = now();
    drop(conn);
    world.work().await;
    world.site.release(&page);
    let old = world.site.page(&page);
    assert!(matches!(old, Some(Some(_))), "the old build won: {old:?}");
    let waiting = world.seconds().await;
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    // 1 s until the worker looks again, and 2 s for the pages themselves.
    let latest = commit + Duration::seconds(20 - 1 - 2);
    let second = waiting[0].run_at;
    assert!((before + AGAIN..=latest).contains(&second), "{second}");
    world.seconds_are_due(1).await;
    world.work().await;
    assert_eq!(world.site.page(&page), Some(None), "the page is gone");

    let mut conn = world.conn().await;
    restore(&mut conn, &ha(), target).await.expect("restore");
    drop(conn);
    world.site.runs();
    world.both_refreshes("restore").await;

    // Two changes, 10 s apart. A build is open from just before the second one for 9 s.
    new_title(world, chapter, "Bản một").await;
    let first_commit = now();
    world.emit(&edited(shop.story.id, chapter)).await;
    world.work().await;
    let first = world.seconds().await;
    assert!(first[0].run_at >= first_commit + AGAIN, "{first:?}");
    world.time_goes_by(10).await;
    world.site.hold(&page).await;
    new_title(world, chapter, "Bản hai").await;
    let second_commit = now();
    world.emit(&edited(shop.story.id, chapter)).await;
    world.work().await;
    let both = world.seconds().await;
    assert_eq!(both.len(), 2, "each change has its own: {both:?}");
    assert_eq!(both[0].second, first[0].second - 10, "the first one stays");
    assert!(both[1].run_at >= second_commit + AGAIN, "{both:?}");
    // The second refresh of the first change meets the open build.
    world.seconds_are_due(1).await;
    world.work().await;
    world.site.release(&page);
    let shown = |text: &str| Some(Some(text.to_owned()));
    assert_eq!(
        world.site.page(&page),
        shown("Bản một"),
        "the old build won"
    );
    world.seconds_are_due(1).await;
    world.work().await;
    assert_eq!(world.site.page(&page), shown("Bản hai"));
}

/// 100 changes in one minute, one each 0.6 s. The worker looks after every second one.
#[tokio::test]
async fn hundred_changes_in_a_minute() {
    let shop = Shop::new().await;
    let world = &shop.world;
    let chapter = shop.story.chapters[1];
    let page = format!("/truyen/{SLUG}/chuong-2");
    let scope = format!("chapter:{chapter}");
    assert!(LANES.contains(&(REFRESH, Lane::Urgent)), "{REFRESH}");
    // Changes that the worker has not seen yet share one job.
    let mut conn = world.conn().await;
    let target = ContentRef::Chapter(chapter);
    for _ in 0..5 {
        hide(&mut conn, &ha(), target, REASON).await.expect("hide");
        restore(&mut conn, &ha(), target).await.expect("restore");
    }
    drop(conn);
    assert_eq!(world.merged().await, 1);
    let runs = world.both_refreshes("ten changes").await;
    assert_eq!(runs, [shop.chapter(2, &[1, 4])]);

    let mut most = 0;
    for change in 1..=100_i64 {
        new_title(world, chapter, &format!("Bản {change}")).await;
        world.emit(&edited(shop.story.id, chapter)).await;
        if change % 2 == 0 {
            world.work().await;
        }
        assert!(world.merged().await <= 1, "change {change}: merged jobs");
        let waiting = world.seconds().await;
        assert!(waiting.iter().all(|row| row.scope == scope), "{waiting:?}");
        assert!(waiting.len() <= 17, "change {change}: {waiting:?}");
        most = most.max(waiting.len());
        // Whole seconds of 0.6 s each.
        world
            .time_goes_by(change * 3 / 5 - (change - 1) * 3 / 5)
            .await;
    }
    assert!(most >= 5, "a change in each second has its own: {most}");
    let last = world.site.page(&page);
    assert_eq!(last, Some(Some("Bản 100".to_owned())), "the last change");
    world.seconds_are_due(i64::MAX).await;
    world.work().await;
    assert_eq!(world.seconds().await, []);
    assert_eq!(world.site.page(&page), last);
    let done = format!(
        "select count(*) from platform.jobs where kind = '{REFRESH}' and dedupe_key ~ '^again:'"
    );
    let done = world.number(&done).await;
    assert!((30..=77).contains(&done), "second refreshes in all: {done}");
}
