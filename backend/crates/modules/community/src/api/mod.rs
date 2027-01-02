//! Community facades (CN-03): followers, what other modules read about
//! comments, and one reader's state on a story. Routes live in the parts
//! and answer `server.not_built` until CM-01 and CM-02 build them.

use std::collections::HashMap;

use kernel::{AppError, ChapterId, CommentId, Ctx, StoryId, UserId};
use platform::ModuleDef;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

pub mod dto;

/// A thin door for the acceptance pack: the function the handler for a
/// deleted user calls, with no logic of its own.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::jobs::forget_user;
}

/// Event types of this crate.
pub mod events {
    use kernel::{ChapterId, CommentId, Event, StoryId, UserId};
    use serde::{Deserialize, Serialize};
    use uuid::Uuid;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CommentCreatedV1 {
        pub comment_id: CommentId,
        pub story_id: StoryId,
        pub chapter_id: Option<ChapterId>,
        pub paragraph_id: Option<String>,
        pub parent_id: Option<CommentId>,
        pub author_id: UserId,
        pub is_author_reply: bool,
        pub first: bool,
    }

    impl Event for CommentCreatedV1 {
        const KIND: &'static str = "community.comment_created.v1";
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CommentVisibilityV1 {
        pub comment_id: CommentId,
        pub story_id: StoryId,
        pub chapter_id: Option<ChapterId>,
        pub paragraph_id: Option<String>,
        pub visible: bool,
    }

    impl Event for CommentVisibilityV1 {
        const KIND: &'static str = "community.comment_visibility.v1";
    }

    /// What was followed: a story or an author.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum FollowTarget {
        Story,
        Author,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct FollowedV1 {
        pub target_type: FollowTarget,
        pub target_id: Uuid,
        pub user_id: UserId,
        pub followed: bool,
        pub first: bool,
    }

    impl Event for FollowedV1 {
        const KIND: &'static str = "community.followed.v1";
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RatingChangedV1 {
        pub story_id: StoryId,
        pub user_id: UserId,
        pub old: Option<u8>,
        pub new: Option<u8>,
        pub first: bool,
    }

    impl Event for RatingChangedV1 {
        const KIND: &'static str = "community.rating_changed.v1";
    }
}

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// The state of a comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommentState {
    Visible,
    Hidden,
    Deleted,
}

impl CommentState {
    fn from_text(text: &str) -> Self {
        match text {
            "visible" => Self::Visible,
            "hidden" => Self::Hidden,
            _ => Self::Deleted,
        }
    }
}

/// What another module may read about a comment. `author` and `body` are
/// `None` unless the comment is visible, also for staff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRef {
    pub id: CommentId,
    pub story: StoryId,
    pub chapter: Option<ChapterId>,
    pub state: CommentState,
    pub author: Option<UserId>,
    pub body: Option<String>,
}

/// Who hid a comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenBy {
    Author,
    Staff,
}

/// What a moderator reads and decides about. Only `moderation` calls
/// [`comment_for_case`], and only behind `moderation.queue.view`;
/// everybody else uses [`comment_refs`], which stays closed for staff too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentForCase {
    pub id: CommentId,
    pub story: StoryId,
    pub chapter: Option<ChapterId>,
    pub state: CommentState,
    pub author: Option<UserId>,
    pub body: Option<String>,
    pub hidden_by: Option<HiddenBy>,
    pub version: String,
}

/// One reader's community state on one story.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MyCommunityState {
    pub following: bool,
    pub following_author: bool,
    pub my_rating: Option<u8>,
}

async fn followers(
    conn: &mut PgConnection,
    table: &str,
    column: &str,
    target: Uuid,
    after: Option<UserId>,
    limit: u32,
) -> Result<Vec<UserId>, AppError> {
    // Sorted by user id: NT-01 pages through this order. `after` need not
    // be a follower any more; an empty page is the end.
    let sql = format!(
        "select user_id from community.{table} \
         where {column} = $1 and ($2::uuid is null or user_id > $2) \
         order by user_id limit $3"
    );
    let rows: Vec<Uuid> = sqlx::query_scalar(&sql)
        .bind(target)
        .bind(after.map(|user| user.as_uuid()))
        .bind(i64::from(limit.min(1_000)))
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(UserId::from_uuid).collect())
}

/// The followers of a story, sorted by user id, at most 1,000.
///
/// # Errors
/// A database error.
pub async fn story_followers(
    conn: &mut PgConnection,
    story: StoryId,
    after: Option<UserId>,
    limit: u32,
) -> Result<Vec<UserId>, AppError> {
    followers(
        conn,
        "story_follows",
        "story_id",
        story.as_uuid(),
        after,
        limit,
    )
    .await
}

/// The followers of an author, sorted by user id, at most 1,000.
///
/// # Errors
/// A database error.
pub async fn author_followers(
    conn: &mut PgConnection,
    author: UserId,
    after: Option<UserId>,
    limit: u32,
) -> Result<Vec<UserId>, AppError> {
    followers(
        conn,
        "author_follows",
        "author_id",
        author.as_uuid(),
        after,
        limit,
    )
    .await
}

/// The real counts of one story, as the counters should show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoryFacts {
    pub story: StoryId,
    pub followers: i64,
    pub comments: i64,
    pub rating_count: i64,
    pub rating_sum: i64,
    pub rating_sq_sum: i64,
}

/// Counts again, in the order asked; zeros for a story without anything.
///
/// # Errors
/// A database error.
pub async fn story_facts(
    conn: &mut PgConnection,
    stories: &[StoryId],
) -> Result<Vec<StoryFacts>, AppError> {
    let ids: Vec<Uuid> = stories.iter().map(StoryId::as_uuid).collect();
    let rows: Vec<(Uuid, i64, i64, i64, i64, i64)> = sqlx::query_as(
        "select n.id, coalesce(f.n, 0), coalesce(c.n, 0), coalesce(r.n, 0), \
                coalesce(r.total, 0), coalesce(r.squares, 0) \
         from unnest($1::uuid[]) with ordinality as n(id, place) \
         left join (select story_id, count(*) as n from community.story_follows \
                     where story_id = any($1) group by story_id) f on f.story_id = n.id \
         left join (select story_id, count(*) as n from community.comments \
                     where story_id = any($1) and state = 'visible' \
                     group by story_id) c on c.story_id = n.id \
         left join (select story_id, count(*) as n, sum(score) as total, \
                           sum(score * score) as squares \
                     from community.ratings where story_id = any($1) \
                     group by story_id) r on r.story_id = n.id \
         order by n.place",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(rows
        .into_iter()
        .map(|row| StoryFacts {
            story: StoryId::from_uuid(row.0),
            followers: row.1,
            comments: row.2,
            rating_count: row.3,
            rating_sum: row.4,
            rating_sq_sum: row.5,
        })
        .collect())
}

/// Comments by id, in the order asked, one query; an id asked twice is
/// answered twice, an unknown one is left out.
///
/// # Errors
/// A database error.
pub async fn comment_refs(
    conn: &mut PgConnection,
    ids: &[CommentId],
) -> Result<Vec<CommentRef>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        story_id: Uuid,
        chapter_id: Option<Uuid>,
        state: String,
        user_id: Option<Uuid>,
        body: String,
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let uuids: Vec<Uuid> = ids.iter().map(CommentId::as_uuid).collect();
    let rows: Vec<Row> = sqlx::query_as(
        "select id, story_id, chapter_id, state::text as state, user_id, body \
         from community.comments where id = any($1)",
    )
    .bind(&uuids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let by_id: HashMap<Uuid, CommentRef> = rows
        .into_iter()
        .map(|row| {
            let state = CommentState::from_text(&row.state);
            let visible = state == CommentState::Visible;
            (
                row.id,
                CommentRef {
                    id: CommentId::from_uuid(row.id),
                    story: StoryId::from_uuid(row.story_id),
                    chapter: row.chapter_id.map(ChapterId::from_uuid),
                    state,
                    author: if visible {
                        row.user_id.map(UserId::from_uuid)
                    } else {
                        None
                    },
                    body: visible.then_some(row.body),
                },
            )
        })
        .collect();
    Ok(ids
        .iter()
        .filter_map(|id| by_id.get(&id.as_uuid()).cloned())
        .collect())
}

/// One comment for a moderation case; `None` for an unknown id. Only
/// `moderation` calls this, and only behind `moderation.queue.view`.
/// The `version` differs after every edit and every change of state or
/// `hidden_by`, and after nothing else.
///
/// # Errors
/// A database error.
pub async fn comment_for_case(
    conn: &mut PgConnection,
    id: CommentId,
) -> Result<Option<CommentForCase>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        story_id: Uuid,
        chapter_id: Option<Uuid>,
        state: String,
        user_id: Option<Uuid>,
        body: String,
        hidden_by: Option<String>,
        version: String,
    }
    let row: Option<Row> = sqlx::query_as(
        "select story_id, chapter_id, state::text as state, user_id, body, hidden_by, \
                md5(state || '|' || coalesce(hidden_by, '') || '|' \
                    || coalesce(to_char(edited_at at time zone 'UTC', \
                                        'YYYY-MM-DD HH24:MI:SS.US'), '') \
                    || '|' || body) as version \
         from community.comments where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(|row| {
        let state = CommentState::from_text(&row.state);
        CommentForCase {
            id,
            story: StoryId::from_uuid(row.story_id),
            chapter: row.chapter_id.map(ChapterId::from_uuid),
            state,
            author: row.user_id.map(UserId::from_uuid),
            // A deleted comment's text is gone for everybody, also while
            // the row still holds it.
            body: (state != CommentState::Deleted).then_some(row.body),
            hidden_by: match row.hidden_by.as_deref() {
                Some("author") => Some(HiddenBy::Author),
                Some("staff") => Some(HiddenBy::Staff),
                _ => None,
            },
            version: row.version,
        }
    }))
}

/// Declared in CN-03; CM-01 builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn hide_comment(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _id: CommentId,
    _reason: &str,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("community.hide"))).await
}

/// Declared in CN-03; CM-01 builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn restore_comment(
    _conn: &mut PgConnection,
    _ctx: &Ctx,
    _id: CommentId,
) -> Result<(), AppError> {
    std::future::ready(Err(platform::not_built("community.hide"))).await
}

/// Whether this reader follows the story and its author, and their
/// rating. For an unknown story everything is `false` and `None`.
///
/// # Errors
/// A database error.
pub async fn my_state(
    conn: &mut PgConnection,
    user: UserId,
    story: StoryId,
) -> Result<MyCommunityState, AppError> {
    let refs = catalog::api::story_refs(conn, &[story]).await?;
    let Some(reference) = refs.first() else {
        return Ok(MyCommunityState {
            following: false,
            following_author: false,
            my_rating: None,
        });
    };
    let (following, following_author, score): (bool, bool, Option<i16>) = sqlx::query_as(
        "select exists(select 1 from community.story_follows \
                        where user_id = $1 and story_id = $2), \
                exists(select 1 from community.author_follows \
                        where user_id = $1 and author_id = $3), \
                (select score from community.ratings \
                  where story_id = $2 and user_id = $1)",
    )
    .bind(user.as_uuid())
    .bind(story.as_uuid())
    .bind(reference.author_id.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(MyCommunityState {
        following,
        following_author,
        my_rating: score.and_then(|s| u8::try_from(s).ok()),
    })
}

/// One definition per part (CN-03).
pub const PARTS: &[ModuleDef] = &[
    crate::parts::write::def(),
    crate::parts::read::def(),
    crate::parts::hide::def(),
    crate::parts::ratings::def(),
    crate::parts::follows::def(),
    crate::parts::inbox::def(),
];

/// What belongs to no part: removing a deleted user's rows and texts.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "community",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: crate::jobs::JOBS,
        subscriptions: crate::jobs::SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use kernel::{Actor, RequestId, Timestamp};
    use platform::testing::TestDb;

    use super::*;

    /// Declared in CN-03, built by CM-01: the facades answer
    /// `server.not_built`, never a made-up value.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_facades_answer_not_built() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        let ctx = Ctx {
            actor: Actor::Guest { device: None },
            request_id: RequestId("cn03-test".to_owned()),
            now: Timestamp::now(),
        };
        let err = hide_comment(&mut conn, &ctx, CommentId::new(), "spam")
            .await
            .expect_err("not built yet");
        assert_eq!((err.status, err.code), (501, "server.not_built"));
        let err = restore_comment(&mut conn, &ctx, CommentId::new())
            .await
            .expect_err("not built yet");
        assert_eq!((err.status, err.code), (501, "server.not_built"));
    }
}
