//! Shared by the acceptance tests of ST-02 in six crates: a connection beside the pool, people,
//! stories and chapters, and random numbers.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this
//! file. CI installs it from `acceptance/packs/ST-02/`.
#![allow(dead_code)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kernel::{ChapterId, StoryId, Timestamp, UserId};
use platform::testing::TestDb;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgConnection};
use time::OffsetDateTime;
use time::macros::datetime;
use uuid::Uuid;

/// 17:00 in Vietnam.
pub const NOW: OffsetDateTime = datetime!(2027-01-15 10:00 UTC);
/// Every wait ends after this time, so a wrong program fails and never hangs.
pub const DEADLINE: Duration = Duration::from_secs(20);

pub fn ts(at: OffsetDateTime) -> Timestamp {
    Timestamp::from_offset(at)
}

/// `NOW` moved by this many seconds.
pub fn sec(seconds: i64) -> Timestamp {
    ts(NOW + time::Duration::seconds(seconds))
}

/// The moment as PostgreSQL reads it.
pub fn sql(at: Timestamp) -> String {
    let micros = at.as_offset().unix_timestamp_nanos() / 1_000;
    format!("(timestamptz 'epoch' + {micros} * interval '1 microsecond')")
}

pub async fn run(conn: &mut PgConnection, text: &str) {
    sqlx::raw_sql(text)
        .execute(conn)
        .await
        .unwrap_or_else(|e| panic!("{text:.300}: {e}"));
}

pub async fn number(conn: &mut PgConnection, text: &str) -> i64 {
    sqlx::query_scalar(text)
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// A connection that does not come from the pool of the program.
pub async fn beside(t: &TestDb) -> PgConnection {
    let url = std::env::var("VOCUC_TEST_DATABASE_URL").expect("VOCUC_TEST_DATABASE_URL");
    let options: PgConnectOptions = url.parse().expect("valid test database URL");
    options
        .database(t.name())
        .connect()
        .await
        .expect("a connection beside the pool")
}

/// An account with an e-mail address that no answer may show.
pub async fn person(conn: &mut PgConnection, handle: &str, created: Timestamp) -> UserId {
    let id = UserId::new();
    let created = sql(created);
    run(
        conn,
        &format!(
            "insert into identity.users (id, handle, email, display_name, status, created_at)
             values ('{id}', '{handle}', '{handle}@example.com', 'Bạn {handle}', 'active',
                     {created})"
        ),
    )
    .await;
    id
}

pub async fn author(conn: &mut PgConnection, handle: &str) -> UserId {
    let id = person(conn, handle, sec(-90 * 86_400)).await;
    run(
        conn,
        &format!(
            "insert into catalog.author_profiles (user_id, pen_name)
             values ('{id}', 'Bút {handle}')"
        ),
    )
    .await;
    id
}

/// A story in this state. Its chapters are added by `chapter`.
pub async fn story(conn: &mut PgConnection, author: UserId, title: &str, state: &str) -> StoryId {
    let id = StoryId::new();
    let deleted = if state == "deleted" { "now()" } else { "null" };
    run(
        conn,
        &format!(
            "insert into catalog.stories (id, slug, author_id, title, review_state,
                 published_chapter_count, first_published_at, last_chapter_at, deleted_at)
             values ('{id}', 's-{id}', '{author}', '{title}', '{state}', 1,
                 '2026-12-01 10:00Z', '2026-12-01 10:00Z', {deleted})"
        ),
    )
    .await;
    id
}

/// A chapter `Chương {number}` in this state.
pub async fn chapter(
    conn: &mut PgConnection,
    story: StoryId,
    number: u32,
    state: &str,
    published: Timestamp,
) -> ChapterId {
    let id = ChapterId::from_uuid(Uuid::now_v7());
    let published = sql(published);
    run(
        conn,
        &format!(
            "insert into catalog.chapters (id, story_id, number, title, state, published_at)
             values ('{id}', '{story}', {number}, 'Chương {number}', '{state}', {published})"
        ),
    )
    .await;
    id
}

/// Is there an index that begins with these columns, for rows of this kind?
pub async fn has_index(conn: &mut PgConnection, table: &str, columns: &str, only: &str) -> bool {
    let count: i64 = sqlx::query_scalar(
        "select count(*) from pg_indexes
         where schemaname || '.' || tablename = $1
           and indexdef like '%(' || $2 || ')%' and indexdef like '%' || $3 || '%'",
    )
    .bind(table)
    .bind(columns)
    .bind(only)
    .fetch_one(conn)
    .await
    .expect("the indexes");
    count == 1
}

/// Random numbers (SplitMix64). The seed is printed, so that a failure can be repeated.
pub struct Random(u64);

impl Random {
    pub fn new() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let seed = u64::try_from(now.as_nanos() & u128::from(u64::MAX)).unwrap();
        println!("seed {seed}");
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 to `end` - 1
    pub fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }
}
