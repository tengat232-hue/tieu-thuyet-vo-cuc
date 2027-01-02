//! What the parts about comments share (CM-01): the row, its locks, the one
//! code path that changes state and counters, and the answer.

pub(crate) mod change;
pub(crate) mod query;
pub(crate) mod show;

use kernel::{AppError, ChapterId, StoryId, UserId};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::{CommentState, db_err};

pub(crate) const COLUMNS: &str = "id, story_id, chapter_id, paragraph_id, parent_id, user_id, \
     story_author_id, body, state, hidden_by, is_author_reply, reply_count, created_at, edited_at";

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct Row {
    pub id: Uuid,
    pub story_id: Uuid,
    pub chapter_id: Option<Uuid>,
    pub paragraph_id: Option<String>,
    pub parent_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    pub story_author_id: Option<Uuid>,
    pub body: String,
    pub state: String,
    pub hidden_by: Option<String>,
    pub is_author_reply: bool,
    pub reply_count: i32,
    pub created_at: OffsetDateTime,
    pub edited_at: Option<OffsetDateTime>,
}

impl Row {
    pub(crate) fn is(&self, state: CommentState) -> bool {
        CommentState::from_text(&self.state) == state
    }

    pub(crate) fn of(&self, user: UserId) -> bool {
        self.user_id == Some(user.as_uuid())
    }
}

pub(crate) fn not_found() -> AppError {
    AppError::not_found("comment.not_found")
}

pub(crate) async fn read(conn: &mut PgConnection, id: Uuid) -> Result<Option<Row>, AppError> {
    sqlx::query_as(&format!(
        "select {COLUMNS} from community.comments where id = $1"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)
}

/// Lock the comment, and before it the first comment of its thread. What is
/// returned was read after the lock.
pub(crate) async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<Option<Row>, AppError> {
    let before = read(conn, id).await?;
    sqlx::query(
        "select id from community.comments \
         where id = $1 or id = (select parent_id from community.comments where id = $1) \
         order by parent_id is not null, id for update",
    )
    .bind(id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(before)
}

/// A place that readers can see.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place {
    pub chapter_number: Option<u32>,
}

/// The place as readers see it: `None` when they cannot.
pub(crate) async fn place(
    conn: &mut PgConnection,
    story: Uuid,
    chapter: Option<Uuid>,
) -> Result<Option<Place>, AppError> {
    let Some(chapter) = chapter else {
        let refs = catalog::api::story_refs(conn, &[StoryId::from_uuid(story)]).await?;
        let here = Place {
            chapter_number: None,
        };
        return Ok(refs.iter().any(|story| story.visible).then_some(here));
    };
    let refs = catalog::api::chapter_refs(conn, &[ChapterId::from_uuid(chapter)]).await?;
    Ok(refs
        .first()
        .filter(|chapter| chapter.visible)
        .map(|chapter| Place {
            chapter_number: chapter.number,
        }))
}
