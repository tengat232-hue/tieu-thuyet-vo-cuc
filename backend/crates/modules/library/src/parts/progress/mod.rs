//! `progress` part: reading progress and read chapters (LB-01).

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use axum::{Json, Router};
use kernel::{AppError, StoryId, Timestamp, UserId};
use platform::access::Session;
use platform::{AppState, ModuleDef};
use sqlx::{Connection, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{
    MergeProgressItem, MergeProgressRequest, MergeProgressResponse, PutProgressRequest,
};
use crate::api::{ReadMark, db_err};
use crate::parts::shelf::forget;
use crate::parts::{
    Fields, answer, check, check_chapter, check_paragraph, must_be_visible, stories,
};

const MOST_ITEMS: usize = 200;
/// The bitmap grows in steps of this many bytes.
const STEP: usize = 128;

#[utoipa::path(
    put,
    path = "/api/v1/me/progress/{storyId}",
    params(("storyId" = Uuid, Path, description = "Story id")),
    request_body = PutProgressRequest,
    responses((status = 204, description = "Saved"))
)]
pub async fn put_progress(
    State(state): State<AppState>,
    Session(person): Session,
    Path(story): Path<Uuid>,
    Json(body): Json<PutProgressRequest>,
) -> Response {
    let now = person.ctx.now;
    answer(
        put_one(&state, person.id, story, body, now).await,
        &person.ctx.request_id,
    )
}

async fn put_one(
    state: &AppState,
    user: UserId,
    story: Uuid,
    body: PutProgressRequest,
    now: Timestamp,
) -> Result<Response, AppError> {
    let mut fields = Fields::new();
    check_chapter(body.chapter_number, "chapterNumber".to_owned(), &mut fields);
    check_paragraph(
        body.paragraph_id.as_deref(),
        "paragraphId".to_owned(),
        &mut fields,
    );
    check(fields)?;
    let mut conn = state.db.acquire().await?;
    must_be_visible(&mut conn, StoryId::from_uuid(story)).await?;
    let place = Place::new(body.chapter_number, body.paragraph_id, body.at, now);
    let mut tx = conn.begin().await.map_err(db_err)?;
    save(&mut tx, user, &BTreeMap::from([(story, place)]), &[story]).await?;
    tx.commit().await.map_err(db_err)?;
    forget(user);
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    post,
    path = "/api/v1/me/progress/merge",
    request_body = MergeProgressRequest,
    responses((status = 200, description = "Merged", body = MergeProgressResponse))
)]
pub async fn merge_progress(
    State(state): State<AppState>,
    Session(person): Session,
    Json(body): Json<MergeProgressRequest>,
) -> Response {
    let now = person.ctx.now;
    answer(
        merge(&state, person.id, body.items, now).await,
        &person.ctx.request_id,
    )
}

async fn merge(
    state: &AppState,
    user: UserId,
    items: Vec<MergeProgressItem>,
    now: Timestamp,
) -> Result<Response, AppError> {
    let mut fields = Fields::new();
    if items.len() > MOST_ITEMS {
        fields.insert("items".to_owned(), "too_many");
        return Err(crate::parts::invalid(fields));
    }
    for (number, item) in items.iter().enumerate() {
        let name = |field: &str| format!("{number}.{field}");
        check_chapter(item.chapter_number, name("chapterNumber"), &mut fields);
        check_paragraph(
            item.paragraph_id.as_deref(),
            name("paragraphId"),
            &mut fields,
        );
    }
    check(fields)?;

    let mut order: Vec<Uuid> = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &items {
        if seen.insert(item.story_id) {
            order.push(item.story_id);
        }
    }
    let ids: Vec<StoryId> = order.iter().copied().map(StoryId::from_uuid).collect();
    let mut conn = state.db.acquire().await?;
    let known = stories(&mut conn, &ids).await?;
    let (taken, skipped): (Vec<Uuid>, Vec<Uuid>) = order
        .into_iter()
        .partition(|id| known.get(id).is_some_and(|story| story.visible));

    let mut places: BTreeMap<Uuid, Place> = BTreeMap::new();
    let mut marks = Vec::new();
    for item in items {
        if !known.get(&item.story_id).is_some_and(|s| s.visible) {
            continue;
        }
        marks.push(ReadMark {
            user,
            story: StoryId::from_uuid(item.story_id),
            chapter_number: item.chapter_number,
        });
        let place = Place::new(item.chapter_number, item.paragraph_id, item.at, now);
        let best = places.entry(item.story_id).or_insert_with(|| place.clone());
        if place > *best {
            *best = place;
        }
    }
    if !places.is_empty() {
        let mut tx = conn.begin().await.map_err(db_err)?;
        save(&mut tx, user, &places, &taken).await?;
        mark_read(&mut tx, &marks).await?;
        tx.commit().await.map_err(db_err)?;
        forget(user);
    }
    drop(skipped);
    let skipped = Vec::new();
    Ok(Json(MergeProgressResponse { skipped }).into_response())
}

/// Where a reader is. The greatest one wins: time, then chapter, then paragraph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    at: OffsetDateTime,
    chapter: i32,
    paragraph: Option<String>,
}

impl Place {
    /// A time in the future counts as now.
    fn new(chapter: u32, paragraph: Option<String>, at: Timestamp, now: Timestamp) -> Self {
        Self {
            at: at.as_offset().max(now.as_offset().min(at.as_offset())),
            chapter: i32::try_from(chapter).unwrap_or(i32::MAX),
            paragraph,
        }
    }
}

/// Saves the places that win, and keeps the time of the shelf in step. `order` says who
/// gets the last free entries of a shelf that is nearly full.
async fn save(
    conn: &mut PgConnection,
    user: UserId,
    places: &BTreeMap<Uuid, Place>,
    order: &[Uuid],
) -> Result<(), AppError> {
    let stories: Vec<Uuid> = order.to_vec();
    let chapters: Vec<i32> = order.iter().map(|id| places[id].chapter).collect();
    let paragraphs: Vec<Option<String>> = order
        .iter()
        .map(|id| places[id].paragraph.clone())
        .collect();
    let times: Vec<OffsetDateTime> = order.iter().map(|id| places[id].at).collect();
    sqlx::query(
        "insert into library.reading_progress as old \
             (user_id, story_id, chapter_number, paragraph_id, updated_at) \
         select $1, new.* \
         from unnest($2::uuid[], $3::int[], $4::text[], $5::timestamptz[]) new \
         on conflict (user_id, story_id) do update \
         set chapter_number = excluded.chapter_number, \
             paragraph_id = excluded.paragraph_id, updated_at = excluded.updated_at \
         where (excluded.updated_at, excluded.chapter_number, \
                coalesce(excluded.paragraph_id, '') collate \"C\") \
             > (old.updated_at, old.chapter_number, \
                coalesce(old.paragraph_id, '') collate \"C\")",
    )
    .bind(user.as_uuid())
    .bind(&stories)
    .bind(&chapters)
    .bind(&paragraphs)
    .bind(&times)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "update library.library_entries e set last_read_at = p.updated_at \
         from library.reading_progress p \
         where e.user_id = $1 and e.story_id = any($2) \
           and p.user_id = e.user_id and p.story_id = e.story_id",
    )
    .bind(user.as_uuid())
    .bind(&stories)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "insert into library.library_entries (user_id, story_id, last_read_at) \
         select p.user_id, p.story_id, p.updated_at \
         from library.reading_progress p \
         where p.user_id = $1 and p.story_id = any($2) \
           and not exists (select from library.library_entries e \
                           where e.user_id = $1 and e.story_id = p.story_id) \
         order by array_position($2, p.story_id) \
         limit (select greatest(0, $3 - count(*)) from library.library_entries \
                where user_id = $1)",
    )
    .bind(user.as_uuid())
    .bind(order)
    .bind(crate::parts::shelf::MOST_ENTRIES)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Byte and bit of a chapter.
const fn place_of(chapter: u32) -> (usize, u8) {
    let bit = chapter - 1;
    ((bit / 8) as usize, 1 << (bit % 8))
}

/// Body of [`crate::api::mark_read`].
pub(crate) async fn mark_read(
    conn: &mut PgConnection,
    batch: &[ReadMark],
) -> Result<Vec<bool>, AppError> {
    let mut fields = Fields::new();
    for mark in batch {
        check_chapter(mark.chapter_number, "chapterNumber".to_owned(), &mut fields);
    }
    check(fields)?;
    if batch.is_empty() {
        return Ok(Vec::new());
    }
    // Always the same order of the rows, so that two batches never wait for each other.
    let keys: BTreeSet<(Uuid, Uuid)> = batch
        .iter()
        .map(|mark| (mark.user.as_uuid(), mark.story.as_uuid()))
        .collect();
    let (users, stories): (Vec<Uuid>, Vec<Uuid>) = keys.into_iter().unzip();
    sqlx::query(
        "insert into library.story_reads (user_id, story_id) \
         select * from unnest($1::uuid[], $2::uuid[]) on conflict do nothing",
    )
    .bind(&users)
    .bind(&stories)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let rows: Vec<(Uuid, Uuid, Vec<u8>)> = sqlx::query_as(
        "select user_id, story_id, read_bitmap from library.story_reads \
         where (user_id, story_id) in (select * from unnest($1::uuid[], $2::uuid[])) \
         order by user_id, story_id",
    )
    .bind(&users)
    .bind(&stories)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let mut bitmaps: BTreeMap<(Uuid, Uuid), Vec<u8>> = rows
        .into_iter()
        .map(|(user, story, bitmap)| ((user, story), bitmap))
        .collect();

    let unread = bitmaps.clone();
    let mut before = Vec::with_capacity(batch.len());
    for mark in batch {
        let bitmap = bitmaps
            .entry((mark.user.as_uuid(), mark.story.as_uuid()))
            .or_default();
        let (byte, bit) = place_of(mark.chapter_number);
        if bitmap.len() <= byte {
            bitmap.resize((byte / STEP + 1) * STEP, 0);
        }
        let old = unread.get(&(mark.user.as_uuid(), mark.story.as_uuid()));
        let old = old.and_then(|old| old.get(byte)).copied();
        before.push(old.unwrap_or(0) & bit != 0);
        bitmap[byte] |= bit;
    }
    let bytes: Vec<Vec<u8>> = users
        .iter()
        .zip(&stories)
        .map(|(user, story)| bitmaps.remove(&(*user, *story)).unwrap_or_default())
        .collect();
    sqlx::query(
        "update library.story_reads r set read_bitmap = new.bitmap \
         from unnest($1::uuid[], $2::uuid[], $3::bytea[]) new (user_id, story_id, bitmap) \
         where r.user_id = new.user_id and r.story_id = new.story_id",
    )
    .bind(&users)
    .bind(&stories)
    .bind(&bytes)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(before)
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(put_progress, merge_progress),
    components(schemas(
        PutProgressRequest,
        MergeProgressRequest,
        MergeProgressItem,
        MergeProgressResponse
    ))
)]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/me/progress/{storyId}", put(put_progress))
        .route("/me/progress/merge", post(merge_progress))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "library",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["library.invalid"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// Every route of this part stands in the document (CN-02).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_are_documented() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("PUT", "/api/v1/me/progress/{storyId}");
        t.documented("POST", "/api/v1/me/progress/merge");
    }
}
