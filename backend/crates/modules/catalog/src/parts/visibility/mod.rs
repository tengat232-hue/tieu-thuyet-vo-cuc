//! `visibility` part: hiding, restoring and taking down a story or a
//! chapter (CT-04). No routes: the commands are the facades of
//! `catalog::api`, and the routes of MO-01 check everything else and write
//! the audit entry and the message to the author.
//!
//! Every command runs in the caller's transaction: the state, the counters
//! of the story, its search row, the blocked cover and the refresh jobs all
//! change together or not at all. No event is sent.

use std::collections::HashSet;

use axum::Router;
use kernel::{AppError, Capability, Ctx, MediaId, StoryId, UserId, text::normalize_vi};
use platform::{AppState, ModuleDef};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::{ContentRef, db_err};
use crate::parts::refresh::{self, Scope};

fn invalid_transition() -> AppError {
    AppError::conflict("story.invalid_transition")
}

struct StoryRow {
    author_id: UserId,
    state: String,
    hidden_from: Option<String>,
    taken_down: bool,
    cover_media_id: Option<Uuid>,
}

struct ChapterRow {
    state: String,
    hidden_from: Option<String>,
    taken_down: bool,
}

/// The locked rows of one target: always the story, and the chapter when the
/// target is a chapter.
struct Locked {
    story_id: StoryId,
    story: StoryRow,
    chapter: Option<ChapterRow>,
}

impl Locked {
    fn state(&self) -> &str {
        self.chapter
            .as_ref()
            .map_or(&self.story.state, |chapter| &chapter.state)
    }

    fn hidden_from(&self) -> Option<&str> {
        match &self.chapter {
            Some(chapter) => chapter.hidden_from.as_deref(),
            None => self.story.hidden_from.as_deref(),
        }
    }

    fn taken_down(&self) -> bool {
        self.chapter
            .as_ref()
            .map_or(self.story.taken_down, |chapter| chapter.taken_down)
    }
}

async fn lock_story(conn: &mut PgConnection, id: StoryId) -> Result<Option<StoryRow>, AppError> {
    let row: Option<(Uuid, String, Option<String>, bool, Option<Uuid>)> = sqlx::query_as(
        "select author_id, review_state::text, hidden_from::text, taken_down, cover_media_id
         from catalog.stories where id = $1 for update",
    )
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(
        |(author_id, state, hidden_from, taken_down, cover_media_id)| StoryRow {
            author_id: UserId::from_uuid(author_id),
            state,
            hidden_from,
            taken_down,
            cover_media_id,
        },
    ))
}

/// Lock the story first, then the chapter, so two commands at the same
/// moment wait for each other in one order and the counters stay right.
async fn lock(conn: &mut PgConnection, target: ContentRef) -> Result<Locked, AppError> {
    match target {
        ContentRef::Story(id) => {
            let story = lock_story(conn, id)
                .await?
                .ok_or_else(|| AppError::not_found("catalog.story_not_found"))?;
            Ok(Locked {
                story_id: id,
                story,
                chapter: None,
            })
        }
        ContentRef::Chapter(id) => {
            let story_id: Option<Uuid> =
                sqlx::query_scalar("select story_id from catalog.chapters where id = $1")
                    .bind(id.as_uuid())
                    .fetch_optional(&mut *conn)
                    .await
                    .map_err(db_err)?;
            let story_id = story_id
                .map(StoryId::from_uuid)
                .ok_or_else(|| AppError::not_found("catalog.chapter_not_found"))?;
            let story = lock_story(conn, story_id)
                .await?
                .ok_or_else(|| AppError::not_found("catalog.chapter_not_found"))?;
            let row: Option<(String, Option<String>, bool)> = sqlx::query_as(
                "select state::text, hidden_from::text, taken_down
                 from catalog.chapters where id = $1 for update",
            )
            .bind(id.as_uuid())
            .fetch_optional(conn)
            .await
            .map_err(db_err)?;
            let (state, hidden_from, taken_down) =
                row.ok_or_else(|| AppError::not_found("catalog.chapter_not_found"))?;
            Ok(Locked {
                story_id,
                story,
                chapter: Some(ChapterRow {
                    state,
                    hidden_from,
                    taken_down,
                }),
            })
        }
    }
}

/// Write the hidden state. `hidden_from` is the state restore returns to.
async fn set_hidden(
    conn: &mut PgConnection,
    target: ContentRef,
    hidden_from: Option<&str>,
    reason: &str,
    taken_down: bool,
) -> Result<(), AppError> {
    match target {
        ContentRef::Story(id) => sqlx::query(
            "update catalog.stories set review_state = 'hidden',
                    hidden_from = $2::text::catalog.review_state,
                    hidden_reason = $3, taken_down = $4
             where id = $1",
        )
        .bind(id.as_uuid())
        .bind(hidden_from)
        .bind(reason)
        .bind(taken_down)
        .execute(conn)
        .await
        .map_err(db_err)?,
        ContentRef::Chapter(id) => sqlx::query(
            "update catalog.chapters set state = 'hidden',
                    hidden_from = $2::text::catalog.chapter_state,
                    hidden_reason = $3, taken_down = $4
             where id = $1",
        )
        .bind(id.as_uuid())
        .bind(hidden_from)
        .bind(reason)
        .bind(taken_down)
        .execute(conn)
        .await
        .map_err(db_err)?,
    };
    Ok(())
}

/// The counters of the story are a full count over its published chapters,
/// and its search row exists exactly when readers may see it. CT-02 and
/// CT-03 call this after their own changes as well.
pub(crate) async fn recount_and_search(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<(), AppError> {
    sqlx::query(
        "update catalog.stories s
         set published_chapter_count = n.chapters, word_count = n.words,
             last_chapter_at = n.last
         from (select count(*)::int as chapters,
                      coalesce(sum(word_count), 0)::bigint as words,
                      max(published_at) as last
               from catalog.chapters where story_id = $1 and state = 'published') n
         where s.id = $1",
    )
    .bind(story.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let row: Option<(
        String,
        String,
        String,
        Vec<String>,
        bool,
        Option<OffsetDateTime>,
    )> = sqlx::query_as(
        "select s.title, a.pen_name::text, s.synopsis,
                    array(select t.name from catalog.story_tags l
                          join catalog.tags t on t.id = l.tag_id
                          where l.story_id = s.id order by t.slug),
                    s.review_state = 'approved' and s.published_chapter_count > 0
                        and s.deleted_at is null,
                    s.last_chapter_at
             from catalog.stories s
             join catalog.author_profiles a on a.user_id = s.author_id
             where s.id = $1",
    )
    .bind(story.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some((title, pen_name, synopsis, tags, visible, last_chapter_at)) = row else {
        return Ok(());
    };
    if !visible {
        sqlx::query("delete from catalog.story_search where story_id = $1")
            .bind(story.as_uuid())
            .execute(conn)
            .await
            .map_err(db_err)?;
        return Ok(());
    }
    // A new row starts with popularity 0; a row that is already there keeps
    // the popularity the search job gave it.
    sqlx::query(
        "insert into catalog.story_search (story_id, doc, title_norm, last_chapter_at)
         values ($1,
                 setweight(to_tsvector('simple', $2), 'A')
                 || setweight(to_tsvector('simple', $3), 'B')
                 || setweight(to_tsvector('simple', $4), 'C')
                 || setweight(to_tsvector('simple', $5), 'D'),
                 $2, $6)
         on conflict (story_id) do update
             set doc = excluded.doc, title_norm = excluded.title_norm,
                 last_chapter_at = excluded.last_chapter_at",
    )
    .bind(story.as_uuid())
    .bind(normalize_vi(&title))
    .bind(normalize_vi(&pen_name))
    .bind(normalize_vi(&tags.join(" ")))
    .bind(normalize_vi(&synopsis))
    .bind(last_chapter_at)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// After the state changed: counters, search row and the refresh of every
/// affected page, in the same transaction. `cover_scopes` are the other
/// stories that lose or regain their cover.
async fn finish(
    conn: &mut PgConnection,
    locked: &Locked,
    target: ContentRef,
    cover_scopes: &[Scope],
) -> Result<(), AppError> {
    recount_and_search(conn, locked.story_id).await?;
    match target {
        ContentRef::Chapter(id) => refresh::request_refresh(conn, Scope::Chapter(id)).await?,
        ContentRef::Story(id) => {
            refresh::request_everywhere(conn, id, locked.story.author_id).await?;
        }
    }
    for scope in cover_scopes {
        refresh::request_refresh(conn, *scope).await?;
    }
    Ok(())
}

/// Hide a story or a chapter, in every state except `deleted`. Hiding what
/// is hidden changes nothing. The cover is not blocked: hiding is often
/// about the text, and would take the picture from other stories.
pub(crate) async fn hide(
    conn: &mut PgConnection,
    _ctx: &Ctx,
    target: ContentRef,
    reason: &str,
) -> Result<(), AppError> {
    let locked = lock(conn, target).await?;
    match locked.state() {
        "deleted" => Err(invalid_transition()),
        "hidden" => Ok(()),
        state => {
            let (state, taken_down) = (state.to_owned(), locked.taken_down());
            set_hidden(conn, target, Some(&state), reason, taken_down).await?;
            finish(conn, &locked, target, &[]).await
        }
    }
}

/// The other stories that use the same picture as this cover, each once:
/// the ones the media facade names for the content, and the ones whose
/// cover is this very file. With the takedown state of each of them.
async fn cover_others(
    conn: &mut PgConnection,
    story: StoryId,
    refs: &[media::api::OwnerRef],
    cover: Uuid,
) -> Result<Vec<(StoryId, bool)>, AppError> {
    let mut ids: Vec<Uuid> = Vec::new();
    let mut seen: HashSet<Uuid> = HashSet::from([story.as_uuid()]);
    for owner in refs {
        if seen.insert(owner.id) {
            ids.push(owner.id);
        }
    }
    let same_file: Vec<Uuid> =
        sqlx::query_scalar("select id from catalog.stories where cover_media_id = $1 order by id")
            .bind(cover)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
    for id in same_file {
        if seen.insert(id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(Uuid, bool)> =
        sqlx::query_as("select id, taken_down from catalog.stories where id = any($1)")
            .bind(&ids)
            .fetch_all(conn)
            .await
            .map_err(db_err)?;
    let taken: std::collections::HashMap<Uuid, bool> = rows.into_iter().collect();
    Ok(ids
        .into_iter()
        .filter_map(|id| taken.get(&id).map(|down| (StoryId::from_uuid(id), *down)))
        .collect())
}

/// Block the cover of a taken-down story. Answers the other stories that
/// lose their cover now: none when the picture was blocked already, which
/// is the case while another story with the same picture is taken down.
/// A cover whose file is gone blocks nothing and stops nothing.
async fn block_cover(
    conn: &mut PgConnection,
    story: StoryId,
    cover: Uuid,
) -> Result<Vec<StoryId>, AppError> {
    let refs = match media::api::block(conn, MediaId::from_uuid(cover)).await {
        Ok(refs) => refs,
        Err(e) if e.code == "media.not_found" => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let others = cover_others(conn, story, &refs, cover).await?;
    if others.iter().any(|(_, taken_down)| *taken_down) {
        return Ok(Vec::new());
    }
    Ok(others.into_iter().map(|(id, _)| id).collect())
}

/// Open the cover of a restored story again, unless another story that is
/// still taken down uses the same picture. Answers the other stories that
/// regain their cover.
async fn unblock_cover(
    conn: &mut PgConnection,
    story: StoryId,
    cover: Uuid,
) -> Result<Vec<StoryId>, AppError> {
    // Blocking again names everybody who uses the picture and changes
    // nothing while it is blocked.
    let refs = match media::api::block(conn, MediaId::from_uuid(cover)).await {
        Ok(refs) => refs,
        Err(e) if e.code == "media.not_found" => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let others = cover_others(conn, story, &refs, cover).await?;
    if others.iter().any(|(_, taken_down)| *taken_down) {
        return Ok(Vec::new());
    }
    media::api::unblock(conn, MediaId::from_uuid(cover)).await?;
    Ok(others.into_iter().map(|(id, _)| id).collect())
}

/// Take a story or a chapter down: like hiding, but only an admin may undo
/// it, and the cover of a story is blocked everywhere. Answers the other
/// stories that lose their cover now, for MO-01 to tell their authors.
/// A second takedown changes nothing and answers nobody.
pub(crate) async fn takedown(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
    legal_reason: &str,
) -> Result<Vec<StoryId>, AppError> {
    if !ctx.actor.can(Capability::ContentTakedown) {
        return Err(AppError::forbidden("auth.forbidden"));
    }
    let locked = lock(conn, target).await?;
    match locked.state() {
        "deleted" => Err(invalid_transition()),
        "hidden" if locked.taken_down() => Ok(Vec::new()),
        state => {
            let hidden_from = if state == "hidden" {
                locked.hidden_from().map(str::to_owned)
            } else {
                Some(state.to_owned())
            };
            let lost = match (target, locked.story.cover_media_id) {
                (ContentRef::Story(id), Some(cover)) => block_cover(conn, id, cover).await?,
                _ => Vec::new(),
            };
            set_hidden(conn, target, hidden_from.as_deref(), legal_reason, true).await?;
            let scopes: Vec<Scope> = lost.iter().copied().map(Scope::Story).collect();
            finish(conn, &locked, target, &scopes).await?;
            Ok(lost)
        }
    }
}

/// Restore a hidden story or chapter to exactly the state before hiding.
/// After a takedown only an admin may, and the cover opens again.
pub(crate) async fn restore(
    conn: &mut PgConnection,
    ctx: &Ctx,
    target: ContentRef,
) -> Result<(), AppError> {
    let locked = lock(conn, target).await?;
    if locked.state() != "hidden" {
        return Err(invalid_transition());
    }
    let Some(hidden_from) = locked.hidden_from().map(str::to_owned) else {
        return Err(invalid_transition());
    };
    if matches!(hidden_from.as_str(), "hidden" | "deleted") {
        return Err(invalid_transition());
    }
    let taken_down = locked.taken_down();
    if taken_down && !ctx.actor.can(Capability::ContentTakedown) {
        return Err(AppError::forbidden("auth.forbidden"));
    }
    let regained = match (target, taken_down, locked.story.cover_media_id) {
        (ContentRef::Story(id), true, Some(cover)) => unblock_cover(conn, id, cover).await?,
        _ => Vec::new(),
    };
    match target {
        ContentRef::Story(id) => sqlx::query(
            "update catalog.stories
             set review_state = $2::text::catalog.review_state,
                 hidden_from = null, hidden_reason = null, taken_down = false
             where id = $1",
        )
        .bind(id.as_uuid())
        .bind(&hidden_from)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?,
        ContentRef::Chapter(id) => sqlx::query(
            "update catalog.chapters
             set state = $2::text::catalog.chapter_state,
                 hidden_from = null, hidden_reason = null, taken_down = false
             where id = $1",
        )
        .bind(id.as_uuid())
        .bind(&hidden_from)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?,
    };
    let scopes: Vec<Scope> = regained.into_iter().map(Scope::Story).collect();
    finish(conn, &locked, target, &scopes).await
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[derive(utoipa::OpenApi)]
#[openapi()]
struct Api;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["story.invalid_transition"],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// This part declares no route.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes().await;
    }
}
