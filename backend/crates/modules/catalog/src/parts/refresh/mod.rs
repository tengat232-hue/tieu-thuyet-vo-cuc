//! `refresh` part: refreshing the public pages after a change (CT-04,
//! ALGORITHMS-R1 section 14). A change asks for a merged job per scope; the
//! job reads from the database what the scope covers now, refreshes those
//! pages at once and plans a second refresh 15 seconds later, so a page
//! build that was already running during the change is replaced as well.
//! No routes.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use axum::Router;
use kernel::{AppError, CacheTag, ChapterId, Event, StoryId, Timestamp, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob};
use platform::ports::PortError;
use platform::{AppState, ModuleDef, SubscriptionDef};
use serde::Deserialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::db_err;
use crate::api::events::{ChapterPublishedV1, StoryChange, StoryChangedV1};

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

/// At most this many paths in one run; the rest continues in a next job.
const PATHS_PER_RUN: usize = 200;

/// The second refresh starts this long after the first run plans it.
const AGAIN_AFTER_SECONDS: i64 = 15;

const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: KIND,
    handler: refresh_job,
    timeout: Duration::from_secs(120),
}];

const SUBSCRIPTIONS: &[SubscriptionDef] = &[
    SubscriptionDef {
        event_kind: StoryChangedV1::KIND,
        handler_kind: KIND,
    },
    SubscriptionDef {
        event_kind: media::api::events::MediaProcessedV1::KIND,
        handler_kind: KIND,
    },
    SubscriptionDef {
        event_kind: ChapterPublishedV1::KIND,
        handler_kind: KIND,
    },
];

fn refresh_job(
    ctx: JobContext,
    payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let result = run(&ctx, &payload).await;
        if let Err(JobError::Retry(e) | JobError::Permanent(e)) = &result {
            tracing::warn!(job_id = ctx.job_id, error = %format!("{e:#}"), "pages not refreshed");
        }
        result
    })
}

/// One job of this kind is either an event to translate into scopes, or the
/// refresh of one scope.
async fn run(ctx: &JobContext, payload: &serde_json::Value) -> Result<(), JobError> {
    if let Some(event) = payload.get("event").and_then(serde_json::Value::as_str) {
        return handle_event(ctx, event, &payload["data"]).await;
    }
    let scope = payload
        .get("scope")
        .and_then(serde_json::Value::as_str)
        .and_then(Scope::parse)
        .ok_or_else(|| JobError::Permanent(anyhow!("unreadable refresh scope")))?;
    let again = payload.get("again").and_then(serde_json::Value::as_i64);
    let from = payload
        .get("from")
        .and_then(serde_json::Value::as_u64)
        .and_then(|from| usize::try_from(from).ok())
        .unwrap_or(0);
    refresh_scope(ctx, scope, again, from).await
}

/// The handler of an event chooses the scopes; the merged jobs then read
/// from the database what each scope covers when they run.
async fn handle_event(
    ctx: &JobContext,
    event: &str,
    data: &serde_json::Value,
) -> Result<(), JobError> {
    if event == ChapterPublishedV1::KIND {
        // `catalog.revalidate_pages` (M0-18) does the first refresh after a
        // publish; this handler only plans the second one.
        let published = ChapterPublishedV1::deserialize(data)
            .map_err(|e| JobError::Permanent(anyhow!("unreadable event data: {e}")))?;
        return plan_second(ctx, Scope::Chapter(published.chapter_id)).await;
    }
    let scopes = if event == StoryChangedV1::KIND {
        let changed = StoryChangedV1::deserialize(data)
            .map_err(|e| JobError::Permanent(anyhow!("unreadable event data: {e}")))?;
        platform::with_tx(&ctx.db, |conn| {
            Box::pin(async move {
                let scopes = story_changed_scopes(conn, &changed).await?;
                request_scopes(conn, &scopes).await
            })
        })
        .await
    } else if event == media::api::events::MediaProcessedV1::KIND {
        let processed = media::api::events::MediaProcessedV1::deserialize(data)
            .map_err(|e| JobError::Permanent(anyhow!("unreadable event data: {e}")))?;
        platform::with_tx(&ctx.db, |conn| {
            Box::pin(async move {
                let stories: Vec<Uuid> = sqlx::query_scalar(
                    "select id from catalog.stories where cover_media_id = $1 order by id",
                )
                .bind(processed.media_id.as_uuid())
                .fetch_all(&mut *conn)
                .await
                .map_err(db_err)?;
                let scopes: Vec<Scope> = stories
                    .into_iter()
                    .map(|id| Scope::Story(StoryId::from_uuid(id)))
                    .collect();
                request_scopes(conn, &scopes).await
            })
        })
        .await
    } else {
        return Err(JobError::Permanent(anyhow!("unknown event {event}")));
    };
    scopes.map_err(JobError::from)
}

async fn story_changed_scopes(
    conn: &mut PgConnection,
    changed: &StoryChangedV1,
) -> Result<Vec<Scope>, AppError> {
    let story = changed.story_id;
    Ok(match changed.change {
        StoryChange::Chapter => changed.chapter_id.map(Scope::Chapter).into_iter().collect(),
        StoryChange::Card => vec![Scope::Story(story)],
        StoryChange::Lists => {
            let mut scopes = vec![Scope::Story(story)];
            // Every old and every new genre and tag, also those that stayed.
            scopes.extend(changed.old_genre_ids.iter().copied().map(Scope::Genre));
            scopes.extend(genre_ids(conn, story).await?.into_iter().map(Scope::Genre));
            scopes.extend(changed.old_tag_ids.iter().copied().map(Scope::Tag));
            scopes.extend(tag_ids(conn, story).await?.into_iter().map(Scope::Tag));
            scopes
        }
        StoryChange::Title | StoryChange::Slug | StoryChange::Visibility => {
            let mut scopes = vec![Scope::StoryAll(story)];
            let author: Option<Uuid> =
                sqlx::query_scalar("select author_id from catalog.stories where id = $1")
                    .bind(story.as_uuid())
                    .fetch_optional(&mut *conn)
                    .await
                    .map_err(db_err)?;
            if let Some(author) = author {
                scopes.push(Scope::Author(UserId::from_uuid(author)));
                scopes.extend(genre_ids(conn, story).await?.into_iter().map(Scope::Genre));
                scopes.extend(tag_ids(conn, story).await?.into_iter().map(Scope::Tag));
            }
            scopes
        }
    })
}

/// When the second refresh is due: the whole second at or after 15 seconds
/// from `now`, so at least 15 and less than 16 seconds later. Exactly on a
/// whole second it is `now` + 15.
fn second_at(now: OffsetDateTime) -> i64 {
    let later = now + time::Duration::seconds(AGAIN_AFTER_SECONDS);
    later.unix_timestamp() + i64::from(later.nanosecond() > 0)
}

/// Plan the second refresh of a scope, as an ordinary job, never a merged
/// one: a change 10 seconds after another one must not share its second
/// refresh. Changes within one second share it through the key.
async fn plan_second(ctx: &JobContext, scope: Scope) -> Result<(), JobError> {
    let second = second_at(ctx.clock.now().as_offset());
    let run_at = OffsetDateTime::from_unix_timestamp(second)
        .map(Timestamp::from_offset)
        .map_err(|e| JobError::Retry(anyhow!("the second refresh time: {e}")))?;
    platform::with_tx(&ctx.db, |conn| {
        Box::pin(async move {
            platform::jobs::enqueue(
                conn,
                NewJob {
                    kind: KIND,
                    payload: payload(scope, Some(second), 0),
                    run_at: Some(run_at),
                    dedupe_key: Some(format!("again:{}:{second}", scope.text())),
                    max_attempts: 8,
                },
            )
            .await
            .map_err(AppError::internal)?;
            Ok(())
        })
    })
    .await
    .map_err(JobError::from)
}

/// Plan the rest of the paths of a long scope. The key is the same when the
/// job that plans it runs again, so the rest is not planned twice.
async fn plan_rest(
    ctx: &JobContext,
    scope: Scope,
    again: Option<i64>,
    from: usize,
) -> Result<(), JobError> {
    let key = match again {
        Some(second) => format!("next:again:{}:{second}:{from}", scope.text()),
        None => format!("next:{}:{from}", scope.text()),
    };
    platform::with_tx(&ctx.db, |conn| {
        Box::pin(async move {
            platform::jobs::enqueue(
                conn,
                NewJob {
                    kind: KIND,
                    payload: payload(scope, again, from),
                    run_at: None,
                    dedupe_key: Some(key),
                    max_attempts: 8,
                },
            )
            .await
            .map_err(AppError::internal)?;
            Ok(())
        })
    })
    .await
    .map_err(JobError::from)
}

/// One page to warm, with the answers besides 200 that are right for it.
struct Page {
    path: String,
    /// A page readers may see: only 200. A page that is gone: 404 or 410.
    /// An old address may also answer 301 or 308.
    allowed: &'static [u16],
}

const MUST_ANSWER: &[u16] = &[];
const GONE: &[u16] = &[404, 410];
const OLD_ADDRESS: &[u16] = &[301, 308];
const OLD_AND_GONE: &[u16] = &[301, 308, 404, 410];

fn page(path: String, visible: bool, old: bool) -> Page {
    let allowed = match (visible, old) {
        (true, false) => MUST_ANSWER,
        (false, false) => GONE,
        (true, true) => OLD_ADDRESS,
        (false, true) => OLD_AND_GONE,
    };
    Page { path, allowed }
}

/// What one run of a scope asks of the website, read from the rows of now.
struct Plan {
    tags: Vec<CacheTag>,
    paths: Vec<Page>,
}

impl Plan {
    fn new(tags: Vec<CacheTag>, mut paths: Vec<Page>) -> Self {
        // Each path once, in the order it first stands.
        let mut seen: HashSet<String> = HashSet::new();
        paths.retain(|page| seen.insert(page.path.clone()));
        Self { tags, paths }
    }
}

const VISIBLE_STORY: &str =
    "s.review_state = 'approved' and s.published_chapter_count > 0 and s.deleted_at is null";

struct StoryPage {
    slug: String,
    author_id: UserId,
    visible: bool,
}

async fn story_page(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<Option<StoryPage>, AppError> {
    let row: Option<(String, Uuid, bool)> = sqlx::query_as(&format!(
        "select s.slug::text, s.author_id, {VISIBLE_STORY}
         from catalog.stories s where s.id = $1"
    ))
    .bind(story.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(|(slug, author_id, visible)| StoryPage {
        slug,
        author_id: UserId::from_uuid(author_id),
        visible,
    }))
}

/// The address of the author page, when the author has an account.
async fn author_path(conn: &mut PgConnection, author: UserId) -> Result<Option<String>, AppError> {
    let public = identity::api::users_public(conn, &[author]).await?;
    Ok(public
        .first()
        .map(|user| format!("/tac-gia/{}", user.handle)))
}

async fn chapter_plan(conn: &mut PgConnection, chapter: ChapterId) -> Result<Plan, AppError> {
    // The paths of `catalog.revalidate_pages`: the chapter, its published
    // neighbours, the story page and the home page.
    let row: Option<(Uuid, Option<i32>, String, String, bool)> = sqlx::query_as(&format!(
        "select c.story_id, c.number, c.state::text, s.slug::text, {VISIBLE_STORY}
         from catalog.chapters c join catalog.stories s on s.id = c.story_id
         where c.id = $1"
    ))
    .bind(chapter.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some((story_id, number, state, slug, story_visible)) = row else {
        // The row is gone: no error, and the home page is still refreshed.
        return Ok(Plan::new(
            vec![CacheTag::Chapter(chapter), CacheTag::Home, CacheTag::Latest],
            vec![page("/".to_owned(), true, false)],
        ));
    };
    let story_id = StoryId::from_uuid(story_id);
    let mut tags = vec![CacheTag::Chapter(chapter)];
    let mut paths = Vec::new();
    if let Some(number) = number {
        let visible = story_visible && state == "published";
        paths.push(page(
            format!("/truyen/{slug}/chuong-{number}"),
            visible,
            false,
        ));
        let neighbours: Vec<(Uuid, i32)> = sqlx::query_as(
            "(select id, number from catalog.chapters
              where story_id = $1 and state = 'published' and number < $2
              order by number desc limit 1)
             union all
             (select id, number from catalog.chapters
              where story_id = $1 and state = 'published' and number > $2
              order by number limit 1)
             order by number",
        )
        .bind(story_id.as_uuid())
        .bind(number)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        for (id, neighbour) in neighbours {
            tags.push(CacheTag::Chapter(ChapterId::from_uuid(id)));
            paths.push(page(
                format!("/truyen/{slug}/chuong-{neighbour}"),
                story_visible,
                false,
            ));
        }
    }
    tags.extend([CacheTag::Story(story_id), CacheTag::Home, CacheTag::Latest]);
    paths.push(page(format!("/truyen/{slug}"), story_visible, false));
    paths.push(page("/".to_owned(), true, false));
    Ok(Plan::new(tags, paths))
}

async fn story_plan(conn: &mut PgConnection, story: StoryId) -> Result<Plan, AppError> {
    let tags = vec![CacheTag::Story(story)];
    let Some(row) = story_page(conn, story).await? else {
        return Ok(Plan::new(tags, Vec::new()));
    };
    let mut paths = vec![page(format!("/truyen/{}", row.slug), row.visible, false)];
    if let Some(author) = author_path(conn, row.author_id).await? {
        paths.push(page(author, true, false));
    }
    Ok(Plan::new(tags, paths))
}

async fn story_all_plan(conn: &mut PgConnection, story: StoryId) -> Result<Plan, AppError> {
    let tags = vec![
        CacheTag::Story(story),
        CacheTag::StoryChapters(story),
        CacheTag::Home,
        CacheTag::Latest,
    ];
    let Some(row) = story_page(conn, story).await? else {
        return Ok(Plan::new(tags, vec![page("/".to_owned(), true, false)]));
    };
    let old_slugs: Vec<String> = sqlx::query_scalar(
        "select slug::text from catalog.story_slug_history
         where story_id = $1 order by slug::text",
    )
    .bind(story.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let numbers: Vec<i32> = sqlx::query_scalar(
        "select number from catalog.chapters
         where story_id = $1 and state = 'published' and number is not null
         order by number",
    )
    .bind(story.as_uuid())
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    // The home page first, so a hidden story does not stay on it, then the
    // address of today and every old one: the story page and every
    // published chapter under each of them.
    let mut paths = vec![page("/".to_owned(), true, false)];
    for (slug, old) in
        std::iter::once((row.slug, false)).chain(old_slugs.into_iter().map(|slug| (slug, true)))
    {
        paths.push(page(format!("/truyen/{slug}"), row.visible, old));
        for number in &numbers {
            paths.push(page(
                format!("/truyen/{slug}/chuong-{number}"),
                row.visible,
                old,
            ));
        }
    }
    Ok(Plan::new(tags, paths))
}

async fn plan(conn: &mut PgConnection, scope: Scope) -> Result<Plan, AppError> {
    match scope {
        Scope::Chapter(id) => chapter_plan(conn, id).await,
        Scope::Story(id) => story_plan(conn, id).await,
        Scope::StoryAll(id) => story_all_plan(conn, id).await,
        Scope::Genre(id) => {
            let slug: Option<String> =
                sqlx::query_scalar("select slug::text from catalog.genres where id = $1")
                    .bind(id)
                    .fetch_optional(conn)
                    .await
                    .map_err(db_err)?;
            let paths = slug
                .map(|slug| page(format!("/the-loai/{slug}"), true, false))
                .into_iter()
                .collect();
            Ok(Plan::new(vec![CacheTag::Genre(id)], paths))
        }
        Scope::Tag(id) => {
            let slug: Option<String> =
                sqlx::query_scalar("select slug::text from catalog.tags where id = $1")
                    .bind(id)
                    .fetch_optional(conn)
                    .await
                    .map_err(db_err)?;
            let paths = slug
                .map(|slug| page(format!("/tag/{slug}"), true, false))
                .into_iter()
                .collect();
            Ok(Plan::new(vec![CacheTag::Tag(id)], paths))
        }
        // Author pages carry no cache tag of their own; `latest`, which
        // `StoryAll` clears, stands on them.
        Scope::Author(id) => {
            let paths = author_path(conn, id)
                .await?
                .map(|path| page(path, true, false))
                .into_iter()
                .collect();
            Ok(Plan::new(Vec::new(), paths))
        }
    }
}

fn port_error(e: PortError) -> JobError {
    if e.is_repeatable() {
        JobError::Retry(e.into())
    } else {
        JobError::Permanent(e.into())
    }
}

/// One run of a scope: the first run plans the second refresh before it
/// calls the website, then one `revalidate` with all tags of the scope and
/// one `warm` with at most 200 of its paths. A continuation sends no tags
/// and plans no second refresh. No connection is kept during a call.
async fn refresh_scope(
    ctx: &JobContext,
    scope: Scope,
    again: Option<i64>,
    from: usize,
) -> Result<(), JobError> {
    if again.is_none() && from == 0 {
        plan_second(ctx, scope).await?;
    }
    let plan = {
        let mut conn = ctx.db.acquire().await.map_err(JobError::from)?;
        plan(&mut conn, scope).await.map_err(JobError::from)?
    };
    let end = from.saturating_add(PATHS_PER_RUN).min(plan.paths.len());
    let slice = if from < plan.paths.len() {
        &plan.paths[from..end]
    } else {
        &[]
    };
    let tags: &[CacheTag] = if from == 0 { &plan.tags } else { &[] };
    let port = &ctx.ports.page_revalidator;
    port.revalidate(tags).await.map_err(port_error)?;
    let paths: Vec<String> = slice.iter().map(|page| page.path.clone()).collect();
    let report = port.warm(&paths).await.map_err(port_error)?;
    let stale: Vec<String> = report
        .failed
        .iter()
        .filter(|(path, status)| {
            !slice
                .iter()
                .find(|page| &page.path == path)
                .is_some_and(|page| page.allowed.contains(status))
        })
        .map(|(path, status)| format!("{path} ({status})"))
        .collect();
    if !stale.is_empty() {
        return Err(JobError::Retry(anyhow!(
            "could not warm {}",
            stale.join(", ")
        )));
    }
    if end < plan.paths.len() {
        plan_rest(ctx, scope, again, end).await?;
    }
    Ok(())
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
        jobs: JOBS,
        subscriptions: SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// The rounding of the second refresh: at least 15 seconds later, on a
    /// whole second, and exactly 15 when the run starts on one.
    #[test]
    fn second_refresh_rounding() {
        let at = |second: i64, millis: i64| {
            OffsetDateTime::from_unix_timestamp(second).expect("a time")
                + time::Duration::milliseconds(millis)
        };
        assert_eq!(second_at(at(1_000, 0)), 1_015);
        assert_eq!(second_at(at(1_000, 1)), 1_016);
        assert_eq!(second_at(at(1_000, 500)), 1_016);
        assert_eq!(second_at(at(1_000, 999)), 1_016);
        assert_eq!(second_at(at(1_001, 0)), 1_016);
    }

    /// This part declares no route.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes().await;
    }
}
