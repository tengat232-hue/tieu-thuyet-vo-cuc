//! `catalog.revalidate_pages` (M0-18): refresh the pages that a published chapter changes.
//!
//! The Next.js copies are expired first, then every page is requested through the nginx
//! refresh listener, which replaces the copy nginx keeps. A page whose request fails stays
//! old for its full TTL, so any unexpected result ends in a retry, which starts again.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::anyhow;
use kernel::{AppError, CacheTag, ChapterId};
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::{PortError, WarmReport};
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::events::ChapterPublishedV1;
use crate::api::{chapter_refs, public_paths, story_refs};

const REVALIDATE_PAGES: &str = "catalog.revalidate_pages";

pub(crate) const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: REVALIDATE_PAGES,
    handler: revalidate_pages,
    timeout: Duration::from_secs(30),
}];

pub(crate) const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: "catalog.chapter_published.v1",
    handler_kind: REVALIDATE_PAGES,
}];

/// What one event refreshes, read from the current rows.
pub(crate) struct Plan {
    pub(crate) tags: Vec<CacheTag>,
    /// Pages to request, in order.
    pub(crate) paths: Vec<String>,
    /// The part of `paths` that readers must no longer see: 404 or 410 is right for them.
    pub(crate) gone: Vec<String>,
}

fn revalidate_pages(
    ctx: JobContext,
    payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let result = refresh(&ctx, &payload).await;
        if let Err(JobError::Retry(e) | JobError::Permanent(e)) = &result {
            tracing::warn!(job_id = ctx.job_id, error = %format!("{e:#}"), "pages not refreshed");
        }
        result
    })
}

async fn refresh(ctx: &JobContext, payload: &serde_json::Value) -> Result<(), JobError> {
    let event = ChapterPublishedV1::deserialize(&payload["data"])
        .map_err(|e| JobError::Permanent(anyhow!("unreadable event data: {e}")))?;
    let plan = load_plan(ctx, &event).await.map_err(JobError::Retry)?;
    let port = &ctx.ports.page_revalidator;
    port.revalidate(&plan.tags).await.map_err(port_error)?;
    let report = port.warm(&plan.paths).await.map_err(port_error)?;
    check(&report, &plan.gone)
}

/// The pool is small and a port call can take seconds, so the connection lives only here.
async fn load_plan(ctx: &JobContext, event: &ChapterPublishedV1) -> anyhow::Result<Plan> {
    let mut conn = ctx.db.pool().acquire().await?;
    plan(&mut conn, event)
        .await
        .map_err(|mut e| e.source.take().unwrap_or_else(|| e.into()))
}

pub(crate) async fn plan(
    conn: &mut PgConnection,
    event: &ChapterPublishedV1,
) -> Result<Plan, AppError> {
    let mut tags = vec![CacheTag::Chapter(event.chapter_id)];
    let mut paths = Vec::new();
    let mut gone = Vec::new();
    if let Some(story) = story_refs(conn, &[event.story_id]).await?.pop() {
        let chapter = chapter_refs(conn, &[event.chapter_id]).await?.pop();
        let number = chapter
            .as_ref()
            .and_then(|c| c.number)
            .unwrap_or(event.number);
        paths.extend(chapter_path(&story.slug, number));
        if !chapter.is_some_and(|c| c.visible) {
            gone.clone_from(&paths);
        }
        for (id, neighbour) in published_neighbours(conn, event, number).await? {
            tags.push(CacheTag::Chapter(id));
            paths.extend(chapter_path(&story.slug, neighbour));
        }
        paths.extend(public_paths(&story.slug, None));
        if !story.visible {
            gone.clone_from(&paths);
        }
    }
    tags.extend([
        CacheTag::Story(event.story_id),
        CacheTag::Home,
        CacheTag::Latest,
    ]);
    paths.push("/".to_owned());
    Ok(Plan { tags, paths, gone })
}

/// `public_paths` lists the story page first, then the chapter page.
fn chapter_path(slug: &str, number: u32) -> Option<String> {
    public_paths(slug, Some(number)).pop()
}

/// One index lookup on `(story_id, number)` in each direction.
const PUBLISHED_NEIGHBOURS: &str = "(select id, number from catalog.chapters \
      where story_id = $1 and state = 'published' and number < $2 \
      order by number desc limit 1) \
     union all \
     (select id, number from catalog.chapters \
      where story_id = $1 and state = 'published' and number > $2 \
      order by number limit 1) \
     order by number";

/// The nearest published chapters before and after `number`, in this order.
async fn published_neighbours(
    conn: &mut PgConnection,
    event: &ChapterPublishedV1,
    number: u32,
) -> Result<Vec<(ChapterId, u32)>, AppError> {
    let rows: Vec<(Uuid, i32)> = sqlx::query_as(PUBLISHED_NEIGHBOURS)
        .bind(event.story_id.as_uuid())
        .bind(i32::try_from(number).unwrap_or(i32::MAX))
        .fetch_all(conn)
        .await
        .map_err(|e| AppError::internal(e.into()))?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, n)| Some((ChapterId::from_uuid(id), u32::try_from(n).ok()?)))
        .collect())
}

fn port_error(e: PortError) -> JobError {
    if e.is_repeatable() {
        JobError::Retry(e.into())
    } else {
        JobError::Permanent(e.into())
    }
}

/// A failed page is fine only when it had to disappear and the website says that it has.
fn check(report: &WarmReport, gone: &[String]) -> Result<(), JobError> {
    let stale: Vec<String> = report
        .failed
        .iter()
        .filter(|(path, status)| !(matches!(status, 404 | 410) && gone.contains(path)))
        .map(|(path, status)| format!("{path} ({status})"))
        .collect();
    if stale.is_empty() {
        return Ok(());
    }
    Err(JobError::Retry(anyhow!(
        "could not warm {}",
        stale.join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::StoryId;
    use platform::testing::TestDb;

    /// A story can have thousands of chapters; the job must not read them all.
    #[tokio::test]
    async fn neighbours_are_index_lookups() {
        let t = TestDb::new().await;
        let story = StoryId::new().as_uuid();
        sqlx::raw_sql(&format!(
            "insert into catalog.author_profiles (user_id, pen_name) values ('{story}', 'Tác Giả');
             insert into catalog.stories (id, slug, author_id, title)
             values ('{story}', 'truyen-dai', '{story}', 'Truyện Dài');
             insert into catalog.chapters (id, story_id, number, title, state)
             select gen_random_uuid(), '{story}', n, 'Chương', 'published'
             from generate_series(1, 5000) n;
             analyze catalog.chapters;"
        ))
        .execute(t.db.pool())
        .await
        .expect("a long story");
        let plan: Vec<String> = sqlx::query_scalar(&format!("explain {PUBLISHED_NEIGHBOURS}"))
            .bind(story)
            .bind(2500)
            .fetch_all(t.db.pool())
            .await
            .expect("query plan");
        let plan = plan.join("\n");
        println!("{plan}");
        assert_eq!(plan.matches("Index").count(), 4, "{plan}");
        assert_eq!(plan.matches("Limit").count(), 2, "{plan}");
        assert!(!plan.contains("Seq Scan"), "{plan}");
        assert!(!plan.contains("Bitmap"), "{plan}");
    }
}
