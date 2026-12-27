//! What other modules read (reference).
#![allow(clippy::pedantic, clippy::nursery)]

use std::collections::HashMap;

use kernel::{AppError, ChapterId, CommentId, StoryId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

pub fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// The followers of a story after this one, by id.
pub async fn story_followers(
    conn: &mut PgConnection,
    story: StoryId,
    after: Option<UserId>,
    limit: u32,
) -> Result<Vec<UserId>, AppError> {
    sqlx::query_scalar(
        "select user_id from community.story_follows
         where story_id = $1 and ($2::uuid is null or user_id > $2) order by user_id limit $3",
    )
    .bind(story)
    .bind(after)
    .bind(i64::from(limit))
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

/// The followers of an author after this one, by id.
pub async fn author_followers(
    conn: &mut PgConnection,
    author: UserId,
    after: Option<UserId>,
    limit: u32,
) -> Result<Vec<UserId>, AppError> {
    sqlx::query_scalar(
        "select user_id from community.author_follows
         where author_id = $1 and ($2::uuid is null or user_id > $2) order by user_id limit $3",
    )
    .bind(author)
    .bind(after)
    .bind(i64::from(limit))
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentState {
    Visible,
    Hidden,
    Deleted,
}

fn state_of(state: &str) -> CommentState {
    match state {
        "visible" => CommentState::Visible,
        "hidden" => CommentState::Hidden,
        _ => CommentState::Deleted,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRef {
    pub id: CommentId,
    pub story: StoryId,
    pub chapter: Option<ChapterId>,
    pub state: CommentState,
    pub author: Option<UserId>,
    pub body: Option<String>,
}

type CommentRow = (
    Uuid,
    StoryId,
    Option<ChapterId>,
    String,
    Option<UserId>,
    String,
);

/// These comments, in the order asked.
pub async fn comment_refs(
    conn: &mut PgConnection,
    ids: &[CommentId],
) -> Result<Vec<CommentRef>, AppError> {
    let asked: Vec<Uuid> = ids.iter().map(CommentId::as_uuid).collect();
    let rows: Vec<CommentRow> = sqlx::query_as(
        "select id, story_id, chapter_id, state, user_id, body
         from community.comments where id = any($1)",
    )
    .bind(&asked)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    let refs: HashMap<Uuid, CommentRef> = rows
        .into_iter()
        .map(|(id, story, chapter, state, author, body)| {
            let state = state_of(&state);
            let shown = state == CommentState::Visible;
            let comment = CommentRef {
                id: CommentId::from_uuid(id),
                story,
                chapter,
                state,
                author: author.filter(|_| shown),
                body: shown.then_some(body),
            };
            (id, comment)
        })
        .collect();
    Ok(asked
        .iter()
        .filter_map(|id| refs.get(id).cloned())
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenBy {
    Author,
    Staff,
}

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

type CaseRow = (
    StoryId,
    Option<ChapterId>,
    String,
    Option<UserId>,
    String,
    Option<String>,
    String,
);

/// What a moderator reads about a comment, hidden text included. Only `moderation` calls
/// this, and only behind `moderation.queue.view`; everybody else uses [`comment_refs`].
pub async fn comment_for_case(
    conn: &mut PgConnection,
    id: CommentId,
) -> Result<Option<CommentForCase>, AppError> {
    let row: Option<CaseRow> = sqlx::query_as(
        "select story_id, chapter_id, state, user_id, body, hidden_by,
             md5(concat_ws('|', state, coalesce(hidden_by, ''),
                 coalesce(extract(epoch from edited_at)::text, ''), body))
         from community.comments where id = $1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(
        |(story, chapter, state, author, body, hidden_by, version)| {
            let state = state_of(&state);
            CommentForCase {
                id,
                story,
                chapter,
                state,
                author,
                body: (state != CommentState::Deleted).then_some(body),
                hidden_by: hidden_by.map(|by| match by.as_str() {
                    "staff" => HiddenBy::Staff,
                    _ => HiddenBy::Author,
                }),
                version,
            }
        },
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MyCommunityState {
    pub following: bool,
    pub following_author: bool,
    pub my_rating: Option<u8>,
}

/// What this reader follows and gave, for the page of one story.
pub async fn my_state(
    conn: &mut PgConnection,
    user: UserId,
    story: StoryId,
) -> Result<MyCommunityState, AppError> {
    let author = catalog::api::story_refs(conn, &[story])
        .await?
        .first()
        .map(|story| story.author_id);
    let (following, following_author, score): (bool, bool, Option<i16>) = sqlx::query_as(
        "select exists (select from community.story_follows where user_id = $1 and story_id = $2),
             exists (select from community.author_follows where user_id = $1 and author_id = $3),
             (select score from community.ratings where user_id = $1 and story_id = $2)",
    )
    .bind(user)
    .bind(story)
    .bind(author)
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    Ok(MyCommunityState {
        following,
        following_author,
        my_rating: score.and_then(|score| u8::try_from(score).ok()),
    })
}
