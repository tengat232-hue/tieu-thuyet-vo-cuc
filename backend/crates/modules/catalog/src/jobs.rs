//! `catalog.revalidate_pages` handler (M0-18).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::{CacheTag, ChapterId};
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::PortError;
use uuid::Uuid;

use crate::api::events::ChapterPublishedV1;

pub const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: "catalog.chapter_published.v1",
    handler_kind: "catalog.revalidate_pages",
}];

pub const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "catalog.revalidate_pages",
    handler: revalidate_pages,
    timeout: Duration::from_secs(30),
}];

fn map_port_error(err: PortError) -> JobError {
    match err {
        PortError::Unavailable(message) => {
            JobError::Retry(anyhow::anyhow!("revalidator unavailable: {message}"))
        }
        PortError::Rejected(status) => {
            JobError::Permanent(anyhow::anyhow!("revalidator rejected: {status}"))
        }
    }
}

struct Plan {
    tags: Vec<CacheTag>,
    paths: Vec<String>,
    /// Paths expected to be gone (404/410 is success).
    gone: Vec<String>,
}

async fn plan(ctx: &JobContext, event: &ChapterPublishedV1) -> Result<Plan, JobError> {
    let mut conn = ctx
        .db
        .pool()
        .acquire()
        .await
        .map_err(|e| JobError::Retry(anyhow::Error::from(e)))?;
    let chapters = crate::api::chapter_refs(&mut conn, &[event.chapter_id])
        .await
        .map_err(|e| JobError::Retry(anyhow::anyhow!("{e}")))?;
    let stories = crate::api::story_refs(&mut conn, &[event.story_id])
        .await
        .map_err(|e| JobError::Retry(anyhow::anyhow!("{e}")))?;
    let chapter = chapters.into_iter().next();
    let number = chapter
        .as_ref()
        .and_then(|c| c.number)
        .unwrap_or(event.number);
    let chapter_visible = chapter.as_ref().is_some_and(|c| c.visible);
    let story = stories.into_iter().next();

    let mut tags = vec![CacheTag::Chapter(event.chapter_id)];
    let Some(story) = story else {
        // Story row purged: no slug, no neighbours.
        tags.extend([
            CacheTag::Story(event.story_id),
            CacheTag::Home,
            CacheTag::Latest,
        ]);
        return Ok(Plan {
            tags,
            paths: vec!["/".to_owned()],
            gone: Vec::new(),
        });
    };

    let neighbours: Vec<(Uuid, i32, bool)> = sqlx::query_as(
        "(select id, number, true from catalog.chapters \
          where story_id = $1 and state = 'published' and number < $2 \
          order by number desc limit 1) \
         union all \
         (select id, number, false from catalog.chapters \
          where story_id = $1 and state = 'published' and number > $2 \
          order by number asc limit 1)",
    )
    .bind(event.story_id.as_uuid())
    .bind(i32::try_from(number).unwrap_or(i32::MAX))
    .fetch_all(&mut *conn)
    .await
    .map_err(|e| JobError::Retry(anyhow::Error::from(e)))?;
    drop(conn);

    let prev = neighbours.iter().find(|(_, _, is_prev)| *is_prev);
    let next = neighbours.iter().find(|(_, _, is_prev)| !*is_prev);
    for neighbour in [prev, next].into_iter().flatten() {
        tags.push(CacheTag::Chapter(ChapterId::from_uuid(neighbour.0)));
    }
    tags.extend([
        CacheTag::Story(event.story_id),
        CacheTag::Home,
        CacheTag::Latest,
    ]);

    let slug = &story.slug;
    let chapter_path = format!("/truyen/{slug}/chuong-{number}");
    let story_path = format!("/truyen/{slug}");
    let mut paths = vec![chapter_path.clone()];
    let mut gone = Vec::new();
    if !chapter_visible || !story.visible {
        gone.push(chapter_path);
    }
    for neighbour in [prev, next].into_iter().flatten() {
        let path = format!("/truyen/{slug}/chuong-{}", neighbour.1);
        if !story.visible {
            gone.push(path.clone());
        }
        paths.push(path);
    }
    if !story.visible {
        gone.push(story_path.clone());
    }
    paths.push(story_path);
    paths.push("/".to_owned());

    Ok(Plan { tags, paths, gone })
}

fn revalidate_pages(
    ctx: JobContext,
    payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let data = payload
            .get("data")
            .cloned()
            .ok_or_else(|| JobError::Permanent(anyhow::anyhow!("missing data")))?;
        let event: ChapterPublishedV1 = serde_json::from_value(data)
            .map_err(|e| JobError::Permanent(anyhow::Error::from(e)))?;

        let plan = plan(&ctx, &event).await?;
        ctx.ports
            .page_revalidator
            .revalidate(&plan.tags)
            .await
            .map_err(map_port_error)?;
        let report = ctx
            .ports
            .page_revalidator
            .warm(&plan.paths)
            .await
            .map_err(map_port_error)?;
        let failed: Vec<_> = report
            .failed
            .into_iter()
            .filter(|(path, status)| {
                !(plan.gone.contains(path) && (*status == 404 || *status == 410))
            })
            .collect();
        if failed.is_empty() {
            Ok(())
        } else {
            tracing::warn!(failed = ?failed, "warm failed after revalidate");
            Err(JobError::Retry(anyhow::anyhow!("warm failed: {failed:?}")))
        }
    })
}
