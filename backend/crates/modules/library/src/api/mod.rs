//! Library facade (LB-01; Release 0.9 step 3): bookshelf, progress,
//! bookmarks. Every write goes through `Cap<LibraryManage>`, so the backend
//! checks the reader/author/admin role on each request that writes.

use std::collections::HashMap;

use kernel::{AppError, Capability, StoryId, Timestamp};
use platform::ModuleDef;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

pub mod dto;

use dto::LibraryItemDto;

/// The capability every library write needs (reader, author and admin have
/// it; a guest or a role without it is refused by the extractor).
pub const LIBRARY_MANAGE: u8 = Capability::LibraryManage as u8;

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

pub(crate) fn story_not_found() -> AppError {
    AppError::not_found("library.story_not_found")
}

/// One merged shelf row before the catalog card is joined in.
#[derive(sqlx::FromRow)]
pub(crate) struct ShelfRow {
    pub story_id: Uuid,
    pub in_reading: bool,
    pub is_favorite: bool,
    pub following: bool,
    pub chapter_number: Option<i32>,
    pub paragraph_id: Option<String>,
    pub highest_read: Option<i32>,
    pub updated_at: OffsetDateTime,
}

/// Entries and progress of one user, merged: a story read but never shelved
/// still shows in history. Newest first.
pub(crate) async fn shelf_rows(
    conn: &mut PgConnection,
    user: Uuid,
) -> Result<Vec<ShelfRow>, AppError> {
    sqlx::query_as(
        "select coalesce(e.story_id, p.story_id) as story_id, \
                coalesce(e.in_reading, false) as in_reading, \
                coalesce(e.is_favorite, false) as is_favorite, \
                coalesce(e.following, false) as following, \
                p.chapter_number, p.paragraph_id, \
                (select max(r.chapter_number) from library.read_chapters r \
                  where r.user_id = $1 and r.story_id = coalesce(e.story_id, p.story_id)) \
                  as highest_read, \
                greatest(coalesce(e.updated_at, p.updated_at), \
                         coalesce(p.updated_at, e.updated_at)) as updated_at \
         from library.entries e \
         full outer join library.progress p \
           on p.user_id = e.user_id and p.story_id = e.story_id \
         where coalesce(e.user_id, p.user_id) = $1 \
         order by updated_at desc",
    )
    .bind(user)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)
}

/// Join shelf rows with catalog cards (LB-01: titles come from
/// `catalog::api::story_cards`, never from catalog tables here).
pub(crate) async fn items(
    conn: &mut PgConnection,
    rows: Vec<ShelfRow>,
) -> Result<Vec<LibraryItemDto>, AppError> {
    let ids: Vec<StoryId> = rows
        .iter()
        .map(|r| StoryId::from_uuid(r.story_id))
        .collect();
    let mut cards: HashMap<Uuid, catalog::api::StoryCard> = HashMap::new();
    for chunk in ids.chunks(100) {
        for card in catalog::api::story_cards(conn, chunk).await? {
            cards.insert(card.id.as_uuid(), card);
        }
    }
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let card = cards.get(&row.story_id)?;
            let highest = row
                .highest_read
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            Some(LibraryItemDto {
                story_id: row.story_id,
                slug: card.slug.clone(),
                title: card.title.clone(),
                author: card.author.pen_name.clone(),
                published_chapter_count: card.published_chapter_count,
                visible: card.visible,
                in_reading: row.in_reading,
                is_favorite: row.is_favorite,
                following: row.following,
                chapter_number: row.chapter_number.and_then(|n| u32::try_from(n).ok()),
                paragraph_id: row.paragraph_id,
                new_chapters: card.published_chapter_count.saturating_sub(highest),
                updated_at: Timestamp::from_offset(row.updated_at),
            })
        })
        .collect())
}

/// The visible card of a story, or 404. Writes name stories by id; a hidden
/// or unknown story cannot be shelved, followed or read further.
pub(crate) async fn visible_card(
    conn: &mut PgConnection,
    story: Uuid,
) -> Result<catalog::api::StoryCard, AppError> {
    let cards = catalog::api::story_cards(conn, &[StoryId::from_uuid(story)]).await?;
    cards
        .into_iter()
        .find(|card| card.visible)
        .ok_or_else(story_not_found)
}

/// One definition per part.
pub const PARTS: &[ModuleDef] = &[
    crate::parts::shelf::def(),
    crate::parts::progress::def(),
    crate::parts::bookmarks::def(),
];

/// What belongs to no part: the error codes of the crate.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "library",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[
            "library.story_not_found",
            "library.bookmark_not_found",
            "library.invalid_progress",
            "library.bookmark_limit",
        ],
        background: &[],
    }
}
