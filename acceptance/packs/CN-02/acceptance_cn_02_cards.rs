//! Acceptance tests for CN-02 (`story_cards`, and verse on its way through the database).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn02_support.rs"]
mod support;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use catalog::api::{self, NewStory, StoryCard};
use http_body_util::BodyExt;
use kernel::{
    Actor, BlockDocument, Ctx, MediaId, ParagraphId, RequestId, StoryId, SystemClock, Timestamp,
    UserId,
};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use support::{ProductionDb, Statements, run, user};
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

/// 2027-01-15T10:00:00Z
const NOW: i64 = 1_800_007_200;

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(seconds).unwrap()
}

/// The same order for the same seed; every order is possible.
fn shuffle<T>(list: &mut [T], mut seed: u64) {
    for last in (1..list.len()).rev() {
        // SplitMix64
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let other = usize::try_from(z % (last as u64 + 1)).unwrap();
        list.swap(last, other);
    }
}

struct Author {
    id: UserId,
    pen_name: String,
    /// `None`: made by `add-story`, without an account.
    handle: Option<String>,
}

async fn author(conn: &mut PgConnection, number: usize) -> Author {
    let pen_name = format!("Mộc Lan {number}");
    let (id, handle) = if number == 0 {
        (UserId::new(), None)
    } else {
        let handle = format!("chi{number}");
        (user(conn, &handle).await, Some(handle))
    };
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(id)
        .bind(&pen_name)
        .execute(conn)
        .await
        .unwrap();
    Author {
        id,
        pen_name,
        handle,
    }
}

async fn picture(conn: &mut PgConnection, owner: UserId, number: u8, state: &str) -> MediaId {
    let id = MediaId::new();
    sqlx::query(
        "insert into media.media (id, owner_id, purpose, state, sha256, dominant_rgb)
         values ($1, $2, 'cover', $3, $4, $5)",
    )
    .bind(id)
    .bind(owner)
    .bind(state)
    .bind(vec![number; 32])
    .bind(vec![0xA0, number, 0x05])
    .execute(conn)
    .await
    .unwrap();
    id
}

/// One story in the state that `change` leaves it in; without `change` it is visible.
async fn story(
    conn: &mut PgConnection,
    author: &Author,
    number: i32,
    title: &str,
    cover: Option<MediaId>,
    change: &str,
) -> StoryId {
    let id = StoryId::new();
    sqlx::query(
        "insert into catalog.stories (id, slug, author_id, title, cover_media_id, review_state,
             progress, published_chapter_count, last_chapter_at)
         values ($1, $2, $3, $4, $5, 'approved',
             (enum_range(null::catalog.story_progress))[1 + $6 % 3], $6, $7)",
    )
    .bind(id)
    .bind(format!("truyen-{number}"))
    .bind(author.id)
    .bind(title)
    .bind(cover)
    .bind(number)
    .bind(at(NOW - i64::from(number) * 60))
    .execute(&mut *conn)
    .await
    .unwrap();
    if !change.is_empty() {
        let sql = format!("update catalog.stories set {change} where id = '{id}'");
        run(conn, &sql).await;
    }
    id
}

async fn cards(conn: &mut PgConnection, ids: &[StoryId]) -> Vec<StoryCard> {
    api::story_cards(conn, ids)
        .await
        .unwrap_or_else(|e| panic!("story_cards: {e:?}"))
}

mod story_cards {
    use super::*;

    #[tokio::test]
    async fn order_and_query_count() {
        let db = ProductionDb::new().await;
        let mut root = db.connect("vocuc_migrator").await;
        let mut authors = Vec::new();
        for number in 0..10 {
            authors.push(author(&mut root, number).await);
        }

        // 94 visible stories. What each card must say is written down next to it.
        let shared = picture(&mut root, authors[1].id, 200, "ready").await;
        let unfinished = picture(&mut root, authors[1].id, 201, "processing").await;
        let mut stories: Vec<StoryId> = Vec::new();
        let mut covers: HashMap<StoryId, MediaId> = HashMap::new();
        let mut expected: HashMap<StoryId, Value> = HashMap::new();
        for number in 1..=94_i32 {
            let author = &authors[usize::try_from(number).unwrap() % 10];
            let title = match number % 4 {
                0 => format!("Kiếm Tôn Vô Cực {number}"),
                1 => format!("Kie\u{302}\u{301}m To\u{302}n Vo\u{302} Cu\u{31b}\u{323}c {number}"),
                2 => format!("🐉 {number}"),
                _ => format!("<script>alert({number})</script>"),
            };
            let cover = match number % 3 {
                0 => {
                    let byte = u8::try_from(number).unwrap();
                    Some(picture(&mut root, author.id, byte, "ready").await)
                }
                1 => Some(shared),
                _ => (number == 5).then_some(unfinished),
            };
            let id = story(&mut root, author, number, &title, cover, "").await;
            if let Some(cover) = cover.filter(|c| *c != unfinished) {
                covers.insert(id, cover);
            }
            // Every second story has no row of counters, like the stories of M0.
            let (reads, ratings, sum) = if number % 2 == 0 {
                let ratings = number % 7;
                let sum = if ratings == 0 { 0 } else { ratings * 4 + 1 };
                (i64::from(number) * 3_000_000_000, ratings, sum)
            } else {
                (0, 0, 0)
            };
            if number % 2 == 0 {
                sqlx::query(
                    "insert into catalog.story_counters
                         (story_id, total_reads, rating_count, rating_sum) values ($1, $2, $3, $4)",
                )
                .bind(id)
                .bind(reads)
                .bind(ratings)
                .bind(sum)
                .execute(&mut root)
                .await
                .unwrap();
            }
            let progress = match number % 3 {
                0 => "ongoing",
                1 => "completed",
                _ => "hiatus",
            };
            let average = (ratings > 0).then(|| f64::from(sum) / f64::from(ratings));
            expected.insert(
                id,
                json!({
                    "id": id,
                    "slug": format!("truyen-{number}"),
                    "title": title,
                    "author": {
                        "userId": author.id,
                        "penName": author.pen_name,
                        "handle": author.handle,
                    },
                    "progress": progress,
                    "publishedChapterCount": number,
                    "lastChapterAt": Timestamp::from_offset(at(NOW - i64::from(number) * 60)),
                    "cover": null,
                    "totalReads": reads,
                    "ratingAvg": average,
                    "ratingCount": ratings,
                }),
            );
            stories.push(id);
        }
        for (id, media) in &covers {
            let sizes = media::api::variants(&mut root, &[*media]).await.unwrap();
            let [sizes] = sizes.as_slice() else {
                panic!("one picture, not {sizes:?}");
            };
            let (s, m, l) = (&sizes.s, &sizes.m, &sizes.l);
            assert!(s.is_some() && m.is_some() && l.is_some());
            let cover = json!({"s": s, "m": m, "l": l, "color": sizes.dominant_color});
            assert!(cover["color"].as_str().unwrap().starts_with("#a0"));
            expected.get_mut(id).unwrap()["cover"] = cover;
        }

        // The program itself, with its own rights.
        let mut app = db.connect("vocuc_app").await;
        let (banned, gone) = ("review_state = 'hidden'", "deleted_at = now()");
        let hidden = [
            story(&mut root, &authors[2], 201, "ẩn", Some(shared), banned).await,
            story(&mut root, &authors[3], 202, "xóa", None, gone).await,
        ];
        let unknown = [StoryId::new(), StoryId::new(), StoryId::new()];
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let seed = u64::try_from(seed.as_nanos() % u128::from(u64::MAX)).unwrap();
        println!("seed {seed}");
        let mut asked = stories.clone();
        asked.extend(hidden);
        asked.extend(unknown);
        asked.push(stories[41]);
        assert_eq!(asked.len(), 100);
        shuffle(&mut asked, seed);

        // The first call may also ask PostgreSQL for the numbers of our types.
        let got = cards(&mut app, &asked).await;
        let got_ids: Vec<StoryId> = got.iter().map(|card| card.id).collect();
        let known = asked.iter().filter(|id| expected.contains_key(*id));
        let wanted: Vec<StoryId> = known.copied().collect();
        assert_eq!(wanted.len(), 95);
        assert_eq!(got_ids, wanted, "seed {seed}: the order asked");
        for card in &got {
            let shown = serde_json::to_value(card).unwrap();
            assert_eq!(shown, expected[&card.id], "seed {seed}");
        }

        // Number 3 has a cover and an author with an account, so there is something to ask.
        let counter = Statements::count(&mut app).await;
        let mut taken = Vec::new();
        for size in [1, 10, 100] {
            let mut ids = asked.clone();
            let place = ids.iter().position(|id| *id == stories[2]).unwrap();
            ids.swap(0, place);
            ids.truncate(size);
            assert!(!cards(&mut app, &ids).await.is_empty());
            taken.push(counter.taken());
        }
        assert_eq!(taken, [3, 3, 3], "queries for 1, 10 and 100 ids");
        // No cover (number 2), so nothing to ask media.
        assert_eq!(cards(&mut app, &stories[1..2]).await.len(), 1);
        assert_eq!(counter.taken(), 2, "queries without a cover");
        assert!(cards(&mut app, &unknown).await.is_empty());
        assert_eq!(counter.taken(), 1, "queries when nothing is found");
        assert!(cards(&mut app, &[]).await.is_empty());
        assert_eq!(counter.taken(), 0, "queries for no ids");
        drop(counter);

        // Every other way to be invisible.
        for (number, change) in [
            (301, "review_state = 'draft'"),
            (302, "review_state = 'pending_review'"),
            (303, "review_state = 'rejected'"),
            (304, "review_state = 'deleted'"),
            (305, "published_chapter_count = 0"),
        ] {
            let id = story(&mut root, &authors[1], number, "ẩn", None, change).await;
            assert!(cards(&mut app, &[id]).await.is_empty(), "{change}");
        }
        let id = story(&mut root, &authors[1], 306, "hiện", None, "").await;
        assert_eq!(cards(&mut app, &[id]).await.len(), 1);

        drop((root, app));
        db.drop().await;
    }
}

mod verse {
    use super::*;

    /// Saved on Windows, with a byte order mark, an indented line and a tab.
    const POEM: &str = "\u{feff}Trăm năm trong cõi người ta,\r\n\
        \u{20} Chữ tài chữ mệnh\tkhéo là ghét nhau.\r\n\r\n\
        Trải qua một cuộc bể dâu,\n\
        Những điều trông thấy mà đau đớn lòng.";

    async fn chapter(t: &TestDb, slug: &str) -> Value {
        let config = Config::from_map(&HashMap::from([
            // The handler gets its pool from the state; this address is never used.
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://nobody@127.0.0.1:1/none".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://thuvienvocuc.example".to_owned(),
            ),
        ]))
        .expect("test config");
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config),
            clock: Arc::new(SystemClock),
            registry: Arc::new(Registry::build(&[catalog::module()]).expect("registry")),
        };
        let app = Router::new()
            .nest("/api/v1", (catalog::module().routes)(Router::new()))
            .layer(axum::Extension(RequestId("acc-cn-02".to_owned())))
            .with_state(state);
        let uri = format!("/api/v1/stories/{slug}/chapters/1");
        let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).expect("JSON")
    }

    fn import(text: &str) -> BlockDocument {
        let mut n = 0;
        BlockDocument::from_plain_text(text, || {
            n += 1;
            ParagraphId::new(format!("p{n}"))
        })
    }

    fn texts(chapter: &Value) -> Vec<&str> {
        let blocks = chapter["content"]["blocks"].as_array().unwrap();
        blocks.iter().map(|b| b["text"].as_str().unwrap()).collect()
    }

    /// From a file into the database and out of the API.
    #[tokio::test]
    async fn survives_the_database() {
        let t = TestDb::new().await;
        let ctx = Ctx {
            actor: Actor::Guest { device: None },
            request_id: RequestId("acc-cn-02".to_owned()),
            now: Timestamp::from_offset(at(NOW)),
        };
        let registry = Registry::build(&[]).expect("empty registry");
        let new = |slug: &str| NewStory {
            slug: Some(slug.to_owned()),
            title: "Truyện Kiều".to_owned(),
            pen_name: "Nguyễn Du".to_owned(),
            synopsis: String::new(),
        };
        let mut conn = t.db.pool().acquire().await.unwrap();
        let poem = import(POEM);
        api::add_story(&mut conn, &ctx, &registry, new("kieu"), "Hồi 1", poem)
            .await
            .expect("a good poem");
        let shown = chapter(&t, "kieu").await;
        let lines = [
            "Trăm năm trong cõi người ta,\nChữ tài chữ mệnh khéo là ghét nhau.",
            "Trải qua một cuộc bể dâu,\nNhững điều trông thấy mà đau đớn lòng.",
        ];
        assert_eq!(texts(&shown), lines);

        // A file with a forbidden character stops, and nothing is stored.
        for (text, path) in [("a\n\nb\u{0}", 1), ("a\n\nb\n\nc\u{202e}", 2)] {
            let bad = import(text);
            let error = api::add_story(&mut conn, &ctx, &registry, new("xau"), "Hồi 1", bad)
                .await
                .expect_err("a forbidden character");
            assert_eq!((error.code, error.status), ("content.invalid", 422));
            let fields = error.fields.expect("the place of the mistake");
            let places: Vec<&String> = fields.keys().collect();
            assert_eq!(places, [&format!("blocks[{path}].text")]);
        }
        let stories: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert_eq!(stories, 1);

        // What is stored already is not checked again: it was good when it was written.
        let changed = sqlx::query(
            "update catalog.chapter_revisions
             set content = jsonb_set(content, '{blocks,0,text}', to_jsonb($1::text))",
        )
        .bind("cũ \u{202e}và\tcũ")
        .execute(&mut *conn)
        .await
        .unwrap();
        assert_eq!(changed.rows_affected(), 1);
        let shown = chapter(&t, "kieu").await;
        assert_eq!(texts(&shown), ["cũ \u{202e}và\tcũ", lines[1]]);
    }
}
