//! A comment as an answer shows it. Text and writer of a comment that is not
//! visible never leave this function.

use std::collections::HashMap;

use identity::api::users_public;
use kernel::{AppError, Timestamp, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{COLUMNS, Row, not_found, read};
use crate::api::dto::{CommentDto, PersonDto};
use crate::api::{CommentState, db_err};

pub(crate) type Names = HashMap<Uuid, PersonDto>;

/// The names of the writers, one query. `users_public` answers an id only
/// once, also when it is asked twice.
pub(crate) async fn names<'a>(
    conn: &mut PgConnection,
    rows: impl Iterator<Item = &'a Row>,
) -> Result<Names, AppError> {
    let mut ids: Vec<Uuid> = rows.filter_map(|row| row.user_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let ids: Vec<UserId> = ids.into_iter().map(UserId::from_uuid).collect();
    let mut users = Vec::new();
    for id in ids {
        users.extend(users_public(conn, &[id]).await?);
    }
    Ok(users
        .into_iter()
        .map(|user| {
            let person = PersonDto {
                id: user.id.as_uuid(),
                handle: user.handle,
                display_name: user.display_name,
            };
            (person.id, person)
        })
        .collect())
}

pub(crate) fn dto(
    row: Row,
    names: &Names,
    chapter_number: Option<u32>,
    replies: Vec<CommentDto>,
) -> CommentDto {
    let state = CommentState::from_text(&row.state);
    let visible = state == CommentState::Visible;
    CommentDto {
        id: row.id,
        state,
        author: row
            .user_id
            .filter(|_| visible)
            .and_then(|id| names.get(&id).cloned()),
        is_author_reply: row.is_author_reply,
        body: visible.then_some(row.body),
        created_at: Timestamp::from_offset(row.created_at),
        edited: visible && row.edited_at.is_some(),
        paragraph_id: row.paragraph_id,
        chapter_number,
        reply_count: u32::try_from(row.reply_count).unwrap_or(0),
        replies,
    }
}

/// One comment, as the answer to its writer.
pub(crate) async fn one(conn: &mut PgConnection, id: Uuid) -> Result<CommentDto, AppError> {
    let row = read(conn, id).await?.ok_or_else(not_found)?;
    let place = super::place(conn, row.story_id, row.chapter_id).await?;
    let names = names(conn, std::iter::once(&row)).await?;
    let number = place.and_then(|place| place.chapter_number);
    Ok(dto(row, &names, number, Vec::new()))
}

/// The first two visible replies of each of these comments, one query.
pub(crate) async fn first_replies(
    conn: &mut PgConnection,
    parents: &[Row],
) -> Result<HashMap<Uuid, Vec<Row>>, AppError> {
    let ids: Vec<Uuid> = parents.iter().map(|row| row.id).collect();
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "select r.* from unnest($1::uuid[]) p cross join lateral \
             (select {COLUMNS} from community.comments \
              where parent_id = p and state = 'visible' order by created_at, id limit 3) r \
         order by r.created_at, r.id"
    ))
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut replies: HashMap<Uuid, Vec<Row>> = HashMap::new();
    for row in rows {
        if let Some(parent) = row.parent_id {
            replies.entry(parent).or_default().push(row);
        }
    }
    Ok(replies)
}
