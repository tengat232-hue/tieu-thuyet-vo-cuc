//! `refresh` part: refreshing the public pages after a change (CT-04,
//! ALGORITHMS-R1 section 14). A change asks for a merged job per scope; the
//! job reads from the database what the scope covers now, refreshes those
//! pages at once and plans a second refresh 15 seconds later, so a page
//! build that was already running during the change is replaced as well.
//! No routes.

use std::collections::HashSet;

use axum::Router;
use kernel::{AppError, ChapterId, StoryId, Timestamp, UserId};
use platform::{AppState, ModuleDef};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::db_err;

/// The job kind of every refresh: the merged first one, the second one and
/// the continuations of a long scope.
pub(crate) const KIND: &str = "catalog.refresh";

/// What one refresh covers. A merged job knows its scope, not the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Chapter(ChapterId),
    Story(StoryId),
    StoryAll(StoryId),
    Genre(i16),
    Tag(Uuid),
    Author(UserId),
}

impl Scope {
    /// The scope as text: the key of its merged job.
    fn text(self) -> String {
        match self {
            Self::Chapter(id) => format!("chapter:{id}"),
            Self::Story(id) => format!("story:{id}"),
            Self::StoryAll(id) => format!("story-all:{id}"),
            Self::Genre(id) => format!("genre:{id}"),
            Self::Tag(id) => format!("tag:{id}"),
            Self::Author(id) => format!("author:{id}"),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let (kind, id) = text.split_once(':')?;
        Some(match kind {
            "chapter" => Self::Chapter(ChapterId::from_uuid(Uuid::parse_str(id).ok()?)),
            "story" => Self::Story(StoryId::from_uuid(Uuid::parse_str(id).ok()?)),
            "story-all" => Self::StoryAll(StoryId::from_uuid(Uuid::parse_str(id).ok()?)),
            "genre" => Self::Genre(id.parse().ok()?),
            "tag" => Self::Tag(Uuid::parse_str(id).ok()?),
            "author" => Self::Author(UserId::from_uuid(Uuid::parse_str(id).ok()?)),
            _ => return None,
        })
    }
}

/// The payload of a refresh job: its scope, the second it belongs to when it
/// is a second refresh, and the number of its first path.
fn payload(scope: Scope, again: Option<i64>, from: usize) -> serde_json::Value {
    serde_json::json!({ "scope": scope.text(), "again": again, "from": from })
}

/// Ask for the pages of this scope to be refreshed, in the caller's
/// transaction: one merged job `catalog.refresh` in the urgent lane, due
/// now. Changes that arrive while it waits share it; a change during its
/// run makes it run once more.
///
/// # Errors
/// Propagates database errors as an internal error.
pub(crate) async fn request_refresh(conn: &mut PgConnection, scope: Scope) -> Result<(), AppError> {
    platform::jobs::enqueue_merged(
        conn,
        KIND,
        &scope.text(),
        payload(scope, None, 0),
        Timestamp::now(),
    )
    .await
    .map_err(AppError::internal)
}

/// Ask for several scopes at once, each of them once.
async fn request_scopes(conn: &mut PgConnection, scopes: &[Scope]) -> Result<(), AppError> {
    let mut asked: HashSet<String> = HashSet::new();
    for scope in scopes {
        if asked.insert(scope.text()) {
            request_refresh(conn, *scope).await?;
        }
    }
    Ok(())
}

/// The genres the story is in now, in id order.
async fn genre_ids(conn: &mut PgConnection, story: StoryId) -> Result<Vec<i16>, AppError> {
    sqlx::query_scalar(
        "select genre_id from catalog.story_genres where story_id = $1 order by genre_id",
    )
    .bind(story.as_uuid())
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

/// The tags the story has now, in slug order.
async fn tag_ids(conn: &mut PgConnection, story: StoryId) -> Result<Vec<Uuid>, AppError> {
    sqlx::query_scalar(
        "select t.id from catalog.story_tags l join catalog.tags t on t.id = l.tag_id
         where l.story_id = $1 order by t.slug",
    )
    .bind(story.as_uuid())
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

/// Title, slug, visibility or review state changed: every page of the story,
/// the author page, and every genre and tag list the story is in.
pub(crate) async fn request_everywhere(
    conn: &mut PgConnection,
    story: StoryId,
    author: UserId,
) -> Result<(), AppError> {
    let mut scopes = vec![Scope::StoryAll(story), Scope::Author(author)];
    scopes.extend(genre_ids(conn, story).await?.into_iter().map(Scope::Genre));
    scopes.extend(tag_ids(conn, story).await?.into_iter().map(Scope::Tag));
    request_scopes(conn, &scopes).await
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
        error_codes: &[],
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
