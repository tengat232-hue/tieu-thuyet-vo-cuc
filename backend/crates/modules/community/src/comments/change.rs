//! The one code path that changes the numbers beside the comments
//! (ALGORITHMS-R1 section 7): v(after) − v(before), in the transaction that
//! changes the state, and the event about it.

use kernel::{AppError, ChapterId, Clock, CommentId, StoryId, UserId};
use platform::Registry;
use sqlx::PgConnection;
use uuid::Uuid;

use super::Row;
use crate::api::events::{CommentCreatedV1, CommentVisibilityV1};
use crate::api::{CommentState, db_err};

/// Add `step` to the numbers of every place where one of these rows stands.
/// The rows of the comments and their parents are locked already; the
/// numbers are locked here, sorted by place.
async fn count(conn: &mut PgConnection, rows: &[Row], step: i32) -> Result<(), AppError> {
    let parents: Vec<Uuid> = rows.iter().filter_map(|row| row.parent_id).collect();
    if !parents.is_empty() {
        sqlx::query(
            "update community.comments c set reply_count = c.reply_count + $2 * k.n \
             from (select id, count(*)::int as n from unnest($1::uuid[]) id group by id) k \
             where c.id = k.id",
        )
        .bind(&parents)
        .bind(step)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    }
    let (chapters, paragraphs): (Vec<Uuid>, Vec<String>) = rows
        .iter()
        .filter_map(|row| {
            let paragraph = row.paragraph_id.clone().unwrap_or_default();
            row.chapter_id.map(|chapter| (chapter, paragraph))
        })
        .unzip();
    if chapters.is_empty() {
        return Ok(());
    }
    for sql in [
        "insert into community.comment_counts (chapter_id, paragraph_id, visible) \
         select distinct c, p, 0 from unnest($1::uuid[], $2::text[]) k(c, p) where $3 <> 0 \
         order by 1, 2 on conflict do nothing",
        "select visible from community.comment_counts \
         where (chapter_id, paragraph_id) in \
               (select c, p from unnest($1::uuid[], $2::text[]) k(c, p)) and $3 <> 0 \
         order by chapter_id, paragraph_id for update",
        "update community.comment_counts n set visible = n.visible + $3 * k.n \
         from (select c, p, count(*)::int as n from unnest($1::uuid[], $2::text[]) k(c, p) \
               group by c, p) k \
         where n.chapter_id = k.c and n.paragraph_id = k.p",
    ] {
        sqlx::query(sql)
            .bind(&chapters)
            .bind(&paragraphs)
            .bind(step)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
    }
    Ok(())
}

/// These comments became visible, or are no longer: numbers and events.
pub(crate) async fn visibility(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    rows: &[Row],
    visible: bool,
) -> Result<(), AppError> {
    count(conn, rows, if visible { 1 } else { -1 }).await?;
    for row in rows {
        let event = CommentVisibilityV1 {
            comment_id: CommentId::from_uuid(row.id),
            story_id: StoryId::from_uuid(row.story_id),
            chapter_id: row.chapter_id.map(ChapterId::from_uuid),
            paragraph_id: row.paragraph_id.clone(),
            visible,
        };
        platform::emit(conn, registry, clock, &event)
            .await
            .map_err(AppError::internal)?;
    }
    Ok(())
}

/// Write a new visible comment.
pub(crate) async fn create(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    row: &Row,
    author: UserId,
) -> Result<(), AppError> {
    let first = sqlx::query(
        "insert into community.first_votes (user_id, story_id, kind) values ($1, $2, 'comment') \
         on conflict do nothing",
    )
    .bind(author.as_uuid())
    .bind(row.story_id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?
    .rows_affected()
        == 1;
    sqlx::query(
        "insert into community.comments (id, story_id, chapter_id, paragraph_id, parent_id, \
             user_id, story_author_id, body, is_author_reply, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(row.id)
    .bind(row.story_id)
    .bind(row.chapter_id)
    .bind(&row.paragraph_id)
    .bind(row.parent_id)
    .bind(row.user_id)
    .bind(row.story_author_id)
    .bind(&row.body)
    .bind(row.is_author_reply)
    .bind(row.created_at)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    count(conn, std::slice::from_ref(row), 1).await?;
    let event = CommentCreatedV1 {
        comment_id: CommentId::from_uuid(row.id),
        story_id: StoryId::from_uuid(row.story_id),
        chapter_id: row.chapter_id.map(ChapterId::from_uuid),
        paragraph_id: row.paragraph_id.clone(),
        parent_id: row.parent_id.map(CommentId::from_uuid),
        author_id: author,
        is_author_reply: row.is_author_reply,
        first,
    };
    platform::emit(conn, registry, clock, &event)
        .await
        .map_err(AppError::internal)?;
    Ok(())
}

/// What a state is called in the table, with who hid it.
pub(crate) type State = (&'static str, Option<&'static str>);

pub(crate) const VISIBLE: State = ("visible", None);
pub(crate) const DELETED: State = ("deleted", None);

/// Bring a locked comment into another state.
pub(crate) async fn set_state(
    conn: &mut PgConnection,
    registry: &Registry,
    clock: &dyn Clock,
    row: &Row,
    (state, hidden_by): State,
) -> Result<(), AppError> {
    sqlx::query(
        "update community.comments set state = $2, hidden_by = $3, \
             body = case when $2 = 'deleted' then '' else body end \
         where id = $1",
    )
    .bind(row.id)
    .bind(state)
    .bind(hidden_by)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let visible = state == VISIBLE.0;
    if row.is(CommentState::Visible) == visible {
        return Ok(());
    }
    visibility(conn, registry, clock, std::slice::from_ref(row), visible).await
}
