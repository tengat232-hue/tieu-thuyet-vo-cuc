//! Hide, restore, take down.

use kernel::{AppError, Capability, Ctx, MediaId, StoryId, normalize_vi};
use media::api::OwnerRef;
use platform::ModuleDef;
use sqlx::PgConnection;
use uuid::Uuid;

use super::fault;
use super::refresh::{Scope, request_refresh, story_scopes};
use crate::api::{ContentRef, db_err};

pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["story.invalid_transition"],
        background: &[],
    }
}

struct Locked {
    story: StoryId,
    table: &'static str,
    column: &'static str,
    id: Uuid,
    state: String,
    taken_down: bool,
}

/// The story is locked first, then the chapter.
async fn lock(conn: &mut PgConnection, target: ContentRef) -> Result<Locked, AppError> {
    let story = match target {
        ContentRef::Story(id) => id,
        ContentRef::Chapter(id) => {
            sqlx::query_scalar("select story_id from catalog.chapters where id = $1")
                .bind(id)
                .fetch_optional(&mut *conn)
                .await
                .map_err(db_err)?
                .ok_or_else(|| AppError::not_found("catalog.chapter_not_found"))?
        }
    };
    let locks = if fault("v10") { "" } else { "for update" };
    let row: Option<(String, bool)> = sqlx::query_as(&format!(
        "select review_state::text, taken_down from catalog.stories where id = $1 {locks}"
    ))
        .bind(story)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
    let row = row.ok_or_else(|| AppError::not_found("catalog.story_not_found"))?;
    let (table, column, id, (state, taken_down)) = match target {
        ContentRef::Story(id) => ("stories", "review_state", id.as_uuid(), row),
        ContentRef::Chapter(id) => {
            let row = sqlx::query_as(
                "select state::text, taken_down from catalog.chapters where id = $1 for update",
            )
            .bind(id)
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
            ("chapters", "state", id.as_uuid(), row)
        }
    };
    if state == "deleted" {
        return Err(AppError::conflict("story.invalid_transition"));
    }
    Ok(Locked {
        story,
        table,
        column,
        id,
        state,
        taken_down,
    })
}

pub(crate) async fn hide(
    conn: &mut PgConnection,
    target: ContentRef,
    reason: &str,
) -> Result<(), AppError> {
    let row = lock(conn, target).await?;
    if row.state == "hidden" && !fault("v2") {
        return Ok(());
    }
    store(conn, &row, reason, false).await?;
    if let (true, Some(cover)) = (fault("v4"), cover_of(conn, target).await?) {
        media::api::block(conn, cover).await?;
    }
    changed(conn, target, row.story).await
}

async fn store(
    conn: &mut PgConnection,
    row: &Locked,
    reason: &str,
    legal: bool,
) -> Result<(), AppError> {
    let (table, column) = (row.table, row.column);
    let before = if fault("v2") { "null" } else { "hidden_from" };
    sqlx::query(&format!(
        "update catalog.{table} set hidden_from = coalesce({before}, {column}),
                {column} = 'hidden', hidden_reason = $2, taken_down = $3, updated_at = now()
         where id = $1"
    ))
    .bind(row.id)
    .bind(reason)
    .bind(legal)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub(crate) async fn takedown(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
    reason: &str,
) -> Result<Vec<StoryId>, AppError> {
    let row = lock(conn, target).await?;
    ctx.actor.require(Capability::ContentTakedown)?;
    if row.taken_down {
        return Ok(Vec::new());
    }
    store(conn, &row, reason, true).await?;
    let mut lost = Vec::new();
    if let Some(cover) = cover_of(conn, target).await? {
        let others = others(&media::api::block(conn, cover).await?, row.story);
        // Another takedown has blocked the picture before: nobody loses it now.
        if !one_is_down(conn, &others).await? {
            if !fault("v6") {
                refresh_all(conn, &others).await?;
            }
            lost = others;
            if fault("v12") {
                lost.push(row.story);
            }
        }
    }
    changed(conn, target, row.story).await?;
    Ok(lost)
}

pub(crate) async fn restore(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
) -> Result<(), AppError> {
    let row = lock(conn, target).await?;
    if row.state != "hidden" {
        return Err(AppError::conflict("story.invalid_transition"));
    }
    if row.taken_down && !fault("v3") {
        ctx.actor.require(Capability::ContentTakedown)?;
    }
    let (table, column) = (row.table, row.column);
    let state = match (fault("v1"), column) {
        (false, _) => "hidden_from",
        (true, "state") => "'published'",
        (true, _) => "'approved'",
    };
    sqlx::query(&format!(
        "update catalog.{table} set {column} = {state}, hidden_from = null,
                hidden_reason = null, taken_down = false, updated_at = now()
         where id = $1"
    ))
    .bind(row.id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    if row.taken_down {
        open_cover(conn, target, row.story).await?;
    }
    changed(conn, target, row.story).await
}

/// Only a story has a cover.
async fn cover_of(
    conn: &mut PgConnection,
    target: ContentRef,
) -> Result<Option<MediaId>, AppError> {
    let ContentRef::Story(id) = target else {
        return Ok(None);
    };
    let cover: Option<Uuid> =
        sqlx::query_scalar("select cover_media_id from catalog.stories where id = $1")
            .bind(id)
            .fetch_one(conn)
            .await
            .map_err(db_err)?;
    Ok(cover.map(MediaId::from_uuid))
}

async fn open_cover(
    conn: &mut PgConnection,
    target: ContentRef,
    story: StoryId,
) -> Result<(), AppError> {
    let Some(cover) = cover_of(conn, target).await? else {
        return Ok(());
    };
    // Blocking twice changes nothing; the answer names everybody who uses the picture.
    let others = others(&media::api::block(conn, cover).await?, story);
    if one_is_down(conn, &others).await? && !fault("v5") {
        return Ok(());
    }
    media::api::unblock(conn, cover).await?;
    refresh_all(conn, &others).await
}

fn others(users: &[OwnerRef], story: StoryId) -> Vec<StoryId> {
    let ids = users.iter().map(|user| StoryId::from_uuid(user.id));
    ids.filter(|id| *id != story).collect()
}

async fn one_is_down(conn: &mut PgConnection, stories: &[StoryId]) -> Result<bool, AppError> {
    let ids: Vec<Uuid> = stories.iter().map(StoryId::as_uuid).collect();
    sqlx::query_scalar(
        "select exists (select 1 from catalog.stories where id = any($1) and taken_down)",
    )
    .bind(ids)
    .fetch_one(conn)
    .await
    .map_err(db_err)
}

async fn refresh_all(conn: &mut PgConnection, stories: &[StoryId]) -> Result<(), AppError> {
    for story in stories {
        request_refresh(conn, Scope::Story(*story)).await?;
    }
    Ok(())
}

async fn changed(
    conn: &mut PgConnection,
    target: ContentRef,
    story: StoryId,
) -> Result<(), AppError> {
    let scopes = match target {
        ContentRef::Story(id) => story_scopes(conn, id).await?,
        ContentRef::Chapter(id) => {
            if !fault("v7") {
                count(conn, story).await?;
            }
            vec![Scope::Chapter(id)]
        }
    };
    search_row(conn, story).await?;
    if fault("v9") {
        for word in ["commit", "begin"] {
            sqlx::query(word)
                .execute(&mut *conn)
                .await
                .map_err(db_err)?;
        }
    }
    for scope in scopes {
        request_refresh(conn, scope).await?;
    }
    Ok(())
}

async fn count(conn: &mut PgConnection, story: StoryId) -> Result<(), AppError> {
    sqlx::query(
        "update catalog.stories s set published_chapter_count = n.chapters, word_count = n.words,
                last_chapter_at = n.last
         from (select count(*) as chapters, coalesce(sum(word_count), 0) as words,
                      max(published_at) as last
               from catalog.chapters where story_id = $1 and state = 'published') n
         where s.id = $1",
    )
    .bind(story)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// A row for a visible story, none for any other.
pub(crate) async fn search_row(conn: &mut PgConnection, story: StoryId) -> Result<(), AppError> {
    let kept = "delete from catalog.story_search where story_id = $1 and exists (select 1
                from catalog.stories where id = $1 and review_state = 'approved')";
    let gone = "delete from catalog.story_search where story_id = $1";
    sqlx::query(if fault("v8") { kept } else { gone })
        .bind(story)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    let row: Option<(String, String, String, Vec<String>)> = sqlx::query_as(
        "select s.title, a.pen_name::text, s.synopsis,
                array(select t.name from catalog.story_tags l join catalog.tags t
                      on t.id = l.tag_id where l.story_id = s.id order by t.slug)
         from catalog.stories s join catalog.author_profiles a on a.user_id = s.author_id
         where s.id = $1 and s.review_state = 'approved' and s.published_chapter_count > 0
           and s.deleted_at is null",
    )
    .bind(story)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some((title, pen_name, synopsis, tags)) = row else {
        return Ok(());
    };
    sqlx::query(
        "insert into catalog.story_search (story_id, doc, title_norm, last_chapter_at)
         select id, setweight(to_tsvector('simple', $2), 'A')
                 || setweight(to_tsvector('simple', $3), 'B')
                 || setweight(to_tsvector('simple', $4), 'C')
                 || setweight(to_tsvector('simple', $5), 'D'), $2, last_chapter_at
         from catalog.stories where id = $1",
    )
    .bind(story)
    .bind(normalize_vi(&title))
    .bind(normalize_vi(&pen_name))
    .bind(normalize_vi(&tags.join(" ")))
    .bind(normalize_vi(&synopsis))
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}
