//! `catalog.refresh`: which pages a change refreshes, at once and 15 s later.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use anyhow::anyhow;
use kernel::{AppError, CacheTag, ChapterId, StoryId, Timestamp, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob, enqueue, enqueue_merged};
use platform::{ModuleDef, SubscriptionDef};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::fault;
use crate::api::events::ChapterPublishedV1;
use crate::api::{chapter_refs, db_err, story_refs};

const REFRESH: &str = "catalog.refresh";
const CHANGED: &str = "catalog.refresh_changed";
const COVER: &str = "catalog.refresh_cover";
const PUBLISHED: &str = "catalog.refresh_published";
const AT_ONCE: usize = 200;

const JOBS: &[JobHandlerDef] = &[
    JobHandlerDef {
        kind: REFRESH,
        handler: |context, payload| Box::pin(refresh(context, payload)),
        timeout: Duration::from_secs(120),
    },
    JobHandlerDef {
        kind: CHANGED,
        handler: |context, payload| Box::pin(story_changed(context, payload)),
        timeout: Duration::from_secs(30),
    },
    JobHandlerDef {
        kind: COVER,
        handler: |context, payload| Box::pin(cover_processed(context, payload)),
        timeout: Duration::from_secs(30),
    },
    JobHandlerDef {
        kind: PUBLISHED,
        handler: |context, payload| Box::pin(chapter_published(context, payload)),
        timeout: Duration::from_secs(30),
    },
];

const SUBSCRIPTIONS: &[SubscriptionDef] = &[
    SubscriptionDef {
        event_kind: "catalog.story_changed.v1",
        handler_kind: CHANGED,
    },
    SubscriptionDef {
        event_kind: <media::api::events::MediaProcessedV1 as kernel::Event>::KIND,
        handler_kind: COVER,
    },
    SubscriptionDef {
        event_kind: "catalog.chapter_published.v1",
        handler_kind: PUBLISHED,
    },
];

pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: JOBS,
        subscriptions: SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Scope {
    Chapter(ChapterId),
    Story(StoryId),
    StoryAll(StoryId),
    Genre(i16),
    Tag(Uuid),
    Author(UserId),
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Chapter(id) => write!(f, "chapter:{id}"),
            Self::Story(id) => write!(f, "story:{id}"),
            Self::StoryAll(id) => write!(f, "story-all:{id}"),
            Self::Genre(id) => write!(f, "genre:{id}"),
            Self::Tag(id) => write!(f, "tag:{id}"),
            Self::Author(id) => write!(f, "author:{id}"),
        }
    }
}

impl FromStr for Scope {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let (kind, id) = text.split_once(':').ok_or_else(|| anyhow!("no scope"))?;
        if kind == "genre" {
            return Ok(Self::Genre(id.parse()?));
        }
        let id: Uuid = id.parse()?;
        Ok(match kind {
            "chapter" => Self::Chapter(ChapterId::from_uuid(id)),
            "story" => Self::Story(StoryId::from_uuid(id)),
            "story-all" => Self::StoryAll(StoryId::from_uuid(id)),
            "tag" => Self::Tag(id),
            "author" => Self::Author(UserId::from_uuid(id)),
            _ => return Err(anyhow!("unknown scope")),
        })
    }
}

pub(crate) async fn request_refresh(conn: &mut PgConnection, scope: Scope) -> Result<(), AppError> {
    let key = scope.to_string();
    enqueue_merged(conn, REFRESH, &key, json!({"scope": key}), Timestamp::now())
        .await
        .map_err(AppError::internal)
}

/// Everything that shows the title, the address or the state of a story.
pub(crate) async fn story_scopes(
    conn: &mut PgConnection,
    story: StoryId,
) -> Result<Vec<Scope>, AppError> {
    let Some(found) = story_refs(conn, &[story]).await?.pop() else {
        return Ok(vec![Scope::StoryAll(story)]);
    };
    let mut scopes = vec![Scope::StoryAll(story), Scope::Author(found.author_id)];
    scopes.extend(lists(conn, story).await?);
    Ok(scopes)
}

async fn lists(conn: &mut PgConnection, story: StoryId) -> Result<Vec<Scope>, AppError> {
    const GENRES: &str = "select genre_id from catalog.story_genres where story_id = $1";
    const TAGS: &str = "select tag_id from catalog.story_tags where story_id = $1";
    let genres: Vec<i16> = sqlx::query_scalar(GENRES)
        .bind(story)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
    let tags: Vec<Uuid> = sqlx::query_scalar(TAGS)
        .bind(story)
        .fetch_all(conn)
        .await
        .map_err(db_err)?;
    let genres = genres.into_iter().map(Scope::Genre);
    Ok(genres.chain(tags.into_iter().map(Scope::Tag)).collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changed {
    story_id: StoryId,
    change: String,
    chapter_id: Option<ChapterId>,
    #[serde(default)]
    old_genre_ids: Vec<i16>,
    #[serde(default)]
    old_tag_ids: Vec<Uuid>,
}

fn retry(e: impl Into<anyhow::Error>) -> JobError {
    JobError::Retry(e.into())
}

fn app(mut e: AppError) -> JobError {
    JobError::Retry(e.source.take().unwrap_or_else(|| e.into()))
}

fn data<T: serde::de::DeserializeOwned>(payload: &Value) -> Result<T, JobError> {
    T::deserialize(&payload["data"]).map_err(|e| JobError::Permanent(e.into()))
}

async fn story_changed(ctx: JobContext, payload: Value) -> Result<(), JobError> {
    let event: Changed = data(&payload)?;
    let mut tx = ctx.db.pool().begin().await.map_err(retry)?;
    let story = event.story_id;
    let mut scopes = match event.change.as_str() {
        "chapter" => event.chapter_id.map(Scope::Chapter).into_iter().collect(),
        "card" => vec![Scope::Story(story)],
        "lists" => {
            let mut scopes = vec![Scope::Story(story)];
            if !fault("r2") {
                scopes.extend(event.old_genre_ids.iter().copied().map(Scope::Genre));
            }
            scopes.extend(event.old_tag_ids.iter().copied().map(Scope::Tag));
            scopes.extend(lists(&mut tx, story).await.map_err(app)?);
            scopes
        }
        _ => story_scopes(&mut tx, story).await.map_err(app)?,
    };
    // Always the same order, so two handlers cannot block each other.
    scopes.sort_by_key(ToString::to_string);
    for scope in scopes {
        request_refresh(&mut tx, scope).await.map_err(app)?;
    }
    tx.commit().await.map_err(retry)
}

async fn cover_processed(ctx: JobContext, payload: Value) -> Result<(), JobError> {
    let event: media::api::events::MediaProcessedV1 = data(&payload)?;
    let mut tx = ctx.db.pool().begin().await.map_err(retry)?;
    let stories: Vec<StoryId> =
        sqlx::query_scalar("select id from catalog.stories where cover_media_id = $1 order by id")
            .bind(event.media_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(retry)?;
    for story in stories {
        request_refresh(&mut tx, Scope::Story(story))
            .await
            .map_err(app)?;
    }
    tx.commit().await.map_err(retry)
}

/// The first refresh is the job of M0-18.
async fn chapter_published(ctx: JobContext, payload: Value) -> Result<(), JobError> {
    let event: ChapterPublishedV1 = data(&payload)?;
    if fault("r12") {
        let mut conn = ctx.db.pool().acquire().await.map_err(retry)?;
        let scope = Scope::Chapter(event.chapter_id);
        return request_refresh(&mut conn, scope).await.map_err(app);
    }
    plan_second(&ctx, Scope::Chapter(event.chapter_id)).await
}

/// The first whole second that is at least 15 s after `now`.
fn second_after(now: Timestamp) -> Result<i64, std::num::TryFromIntError> {
    const SECOND: i128 = 1_000_000_000;
    i64::try_from((now.as_offset().unix_timestamp_nanos() + 16 * SECOND - 1) / SECOND)
}

async fn plan_second(ctx: &JobContext, scope: Scope) -> Result<(), JobError> {
    if fault("r7") {
        return Ok(());
    }
    let late = i64::from(fault("r11"));
    let second = second_after(ctx.clock.now()).map_err(retry)? - late;
    let at = OffsetDateTime::from_unix_timestamp(second).map_err(retry)?;
    let job = NewJob {
        kind: REFRESH,
        payload: json!({"scope": scope.to_string(), "again": true}),
        run_at: (!fault("r8")).then_some(Timestamp::from_offset(at)),
        dedupe_key: Some(format!("again:{scope}:{second}")),
        ..NewJob::default()
    };
    let mut conn = ctx.db.pool().acquire().await.map_err(retry)?;
    if fault("r9") {
        let (key, at) = (format!("again:{scope}"), Timestamp::from_offset(at));
        let done = enqueue_merged(&mut conn, REFRESH, &key, job.payload, at).await;
        return done.map_err(JobError::Retry);
    }
    enqueue(&mut conn, job).await.map_err(JobError::Retry)?;
    Ok(())
}

#[derive(Deserialize)]
struct Work {
    scope: String,
    #[serde(default)]
    again: bool,
    #[serde(default)]
    from: usize,
}

#[derive(Default)]
struct Pages {
    tags: Vec<CacheTag>,
    paths: Vec<Page>,
}

struct Page {
    path: String,
    gone: bool,
    old: bool,
}

fn open(path: String) -> Page {
    Page {
        path,
        gone: false,
        old: false,
    }
}

async fn refresh(ctx: JobContext, payload: Value) -> Result<(), JobError> {
    let work = Work::deserialize(&payload).map_err(|e| JobError::Permanent(e.into()))?;
    let scope: Scope = work.scope.parse().map_err(JobError::Permanent)?;
    let first = work.from == 0 || fault("r6");
    if first && !work.again && !fault("r10") {
        plan_second(&ctx, scope).await?;
    }
    let pages = {
        let mut conn = ctx.db.pool().acquire().await.map_err(retry)?;
        pages(&mut conn, scope).await.map_err(app)?
    };
    let kept = match fault("r13") {
        true => Some(ctx.db.pool().acquire().await.map_err(retry)?),
        false => None,
    };
    let port = &ctx.ports.page_revalidator;
    if (work.from == 0 || fault("r5")) && !pages.tags.is_empty() {
        port.revalidate(&pages.tags).await.map_err(retry)?;
    }
    let next = work.from + AT_ONCE;
    let more = pages.paths.len() > next && !fault("r4");
    let part: Vec<Page> = pages
        .paths
        .into_iter()
        .skip(work.from)
        .take(AT_ONCE)
        .collect();
    let paths: Vec<String> = part.iter().map(|page| page.path.clone()).collect();
    let report = port.warm(&paths).await.map_err(retry)?;
    drop(kept);
    if fault("r10") && first && !work.again {
        plan_second(&ctx, scope).await?;
    }
    for (path, status) in &report.failed {
        let page = part.iter().find(|page| page.path == *path);
        let fine = page.is_some_and(|page| match status {
            404 | 410 => page.gone || fault("r14"),
            301 | 308 => page.old,
            _ => false,
        });
        if !fine {
            return Err(JobError::Retry(anyhow!("{path} answers {status}")));
        }
    }
    if more {
        let job = NewJob {
            kind: REFRESH,
            payload: json!({"scope": work.scope, "again": work.again, "from": next}),
            dedupe_key: Some(format!("next:{scope}:{next}:{}", ctx.job_id)),
            ..NewJob::default()
        };
        let mut conn = ctx.db.pool().acquire().await.map_err(retry)?;
        enqueue(&mut conn, job).await.map_err(JobError::Retry)?;
    }
    Ok(())
}

async fn author_page(conn: &mut PgConnection, author: UserId) -> Result<Option<Page>, AppError> {
    let user = identity::api::users_public(conn, &[author]).await?.pop();
    Ok(user.map(|user| open(format!("/tac-gia/{}", user.handle))))
}

async fn pages(conn: &mut PgConnection, scope: Scope) -> Result<Pages, AppError> {
    let mut pages = Pages::default();
    match scope {
        Scope::Chapter(id) => return chapter_pages(conn, id).await,
        Scope::StoryAll(id) => return all_pages(conn, id).await,
        Scope::Story(id) => {
            pages.tags.push(CacheTag::Story(id));
            if let Some(story) = story_refs(conn, &[id]).await?.pop() {
                pages.paths.push(Page {
                    path: format!("/truyen/{}", story.slug),
                    gone: !story.visible,
                    old: false,
                });
                pages
                    .paths
                    .extend(author_page(conn, story.author_id).await?);
            }
        }
        Scope::Author(id) => pages.paths.extend(author_page(conn, id).await?),
        Scope::Genre(id) => {
            pages.tags.push(CacheTag::Genre(id));
            let slug: Option<String> =
                sqlx::query_scalar("select slug from catalog.genres where id = $1")
                    .bind(id)
                    .fetch_optional(conn)
                    .await
                    .map_err(db_err)?;
            pages
                .paths
                .extend(slug.map(|slug| open(format!("/the-loai/{slug}"))));
        }
        Scope::Tag(id) => {
            pages.tags.push(CacheTag::Tag(id));
            let slug: Option<String> =
                sqlx::query_scalar("select slug::text from catalog.tags where id = $1")
                    .bind(id)
                    .fetch_optional(conn)
                    .await
                    .map_err(db_err)?;
            pages
                .paths
                .extend(slug.map(|slug| open(format!("/tag/{slug}"))));
        }
    }
    Ok(pages)
}

async fn chapter_pages(conn: &mut PgConnection, id: ChapterId) -> Result<Pages, AppError> {
    let found = chapter_refs(conn, &[id]).await?.pop();
    let Some((chapter, number)) = found.and_then(|c| c.number.map(|n| (c, n))) else {
        return Ok(Pages {
            tags: vec![CacheTag::Chapter(id)],
            paths: Vec::new(),
        });
    };
    let event = ChapterPublishedV1 {
        story_id: chapter.story_id,
        chapter_id: id,
        number,
        author_id: UserId::from_uuid(Uuid::nil()),
    };
    let plan = crate::jobs::plan(conn, &event).await?;
    let gone = plan.gone;
    let before = chapter_before(conn, &chapter, number).await?;
    let page = |path: String| Page {
        gone: gone.contains(&path),
        old: false,
        path,
    };
    Ok(Pages {
        tags: plan.tags,
        paths: plan
            .paths
            .into_iter()
            .filter(|path| !before.iter().any(|end| path.ends_with(end)))
            .map(page)
            .collect(),
    })
}

/// The fault r1: the end of the address of the chapter before, which is then forgotten.
async fn chapter_before(
    conn: &mut PgConnection,
    chapter: &crate::api::ChapterRef,
    number: u32,
) -> Result<Option<String>, AppError> {
    if !fault("r1") {
        return Ok(None);
    }
    let before: Option<i32> = sqlx::query_scalar(
        "select max(number) from catalog.chapters
         where story_id = $1 and state = 'published' and number < $2",
    )
    .bind(chapter.story_id)
    .bind(i32::try_from(number).unwrap_or(i32::MAX))
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    Ok(before.map(|n| format!("/chuong-{n}")))
}

async fn all_pages(conn: &mut PgConnection, id: StoryId) -> Result<Pages, AppError> {
    let mut pages = Pages {
        tags: vec![
            CacheTag::Story(id),
            CacheTag::StoryChapters(id),
            CacheTag::Home,
            CacheTag::Latest,
        ],
        paths: Vec::new(),
    };
    if !fault("r15") {
        pages.paths.push(open("/".to_owned()));
    }
    let Some(story) = story_refs(conn, &[id]).await?.pop() else {
        return Ok(pages);
    };
    let numbers: Vec<i32> = sqlx::query_scalar(
        "select number from catalog.chapters where story_id = $1 and state = 'published'
         order by number",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let old: Vec<String> = sqlx::query_scalar(
        "select slug::text from catalog.story_slug_history where story_id = $1 order by slug",
    )
    .bind(id)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    let old = if fault("r3") { Vec::new() } else { old };
    for (place, slug) in std::iter::once(story.slug).chain(old).enumerate() {
        let page = |path: String| Page {
            path,
            gone: !story.visible,
            old: place > 0,
        };
        pages.paths.push(page(format!("/truyen/{slug}")));
        for number in &numbers {
            pages
                .paths
                .push(page(format!("/truyen/{slug}/chuong-{number}")));
        }
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_up_to_the_next_second() {
        for (nanos, expected) in [
            (0, 1_015),
            (1, 1_016),
            (999_999_998, 1_016),
            (999_999_999, 1_016),
        ] {
            let now = OffsetDateTime::from_unix_timestamp(1_000).unwrap();
            let now = Timestamp::from_offset(now + Duration::from_nanos(nanos));
            assert_eq!(second_after(now).unwrap(), expected, "{nanos}");
        }
    }
}
