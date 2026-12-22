//! `catalog.revalidate_pages` handler (M0-18).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::CacheTag;
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::PortError;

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

        let tags = [
            CacheTag::Chapter(event.chapter_id),
            CacheTag::StoryChapters(event.story_id),
            CacheTag::Story(event.story_id),
            CacheTag::Home,
            CacheTag::Latest,
        ];
        ctx.ports
            .page_revalidator
            .revalidate(&tags)
            .await
            .map_err(map_port_error)?;

        // Re-read current visibility; warm only if still visible.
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
        let chapter_visible = chapters.first().is_some_and(|c| c.visible);
        let story = stories.into_iter().next();
        let story_visible = story.as_ref().is_some_and(|s| s.visible);
        if chapter_visible && story_visible {
            let slug = story.map(|s| s.slug).unwrap_or_default();
            let mut paths = crate::api::public_paths(&slug, Some(event.number));
            paths.reverse();
            paths.push("/".to_owned());
            let report = ctx
                .ports
                .page_revalidator
                .warm(&paths)
                .await
                .map_err(map_port_error)?;
            if !report.failed.is_empty() {
                tracing::warn!(
                    failed = ?report.failed,
                    "warm partially failed after revalidate"
                );
            }
        }
        Ok(())
    })
}
