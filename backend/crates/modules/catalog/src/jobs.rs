//! `catalog.revalidate_pages` job handler (M0-18 verify stub, DO NOT MERGE).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::CacheTag;
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::PortError;
use serde_json::Value;

use crate::api::events::ChapterPublishedV1;
use crate::api::{chapter_refs, public_paths, story_refs};

pub const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: "catalog.revalidate_pages",
    handler: revalidate_pages,
    timeout: Duration::from_secs(30),
}];

pub const SUBSCRIPTIONS: &[SubscriptionDef] = &[SubscriptionDef {
    event_kind: "catalog.chapter_published.v1",
    handler_kind: "catalog.revalidate_pages",
}];

fn revalidate_pages(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let event: ChapterPublishedV1 = serde_json::from_value(payload["data"].clone())
            .map_err(|e| JobError::Permanent(e.into()))?;
        let tags = vec![
            CacheTag::Chapter(event.chapter_id),
            CacheTag::StoryChapters(event.story_id),
            CacheTag::Story(event.story_id),
            CacheTag::Home,
            CacheTag::Latest,
        ];
        if let Err(err) = ctx.ports.page_revalidator.revalidate(&tags).await {
            return match err {
                PortError::Unavailable(_) => Err(JobError::Retry(err.into())),
                PortError::Rejected(_) => Err(JobError::Permanent(err.into())),
            };
        }
        let mut conn = ctx
            .db
            .pool()
            .acquire()
            .await
            .map_err(|e| JobError::Retry(e.into()))?;
        let stories = story_refs(&mut conn, &[event.story_id])
            .await
            .map_err(|e| JobError::Retry(e.into()))?;
        let chapters = chapter_refs(&mut conn, &[event.chapter_id])
            .await
            .map_err(|e| JobError::Retry(e.into()))?;
        let (Some(story), Some(chapter)) = (stories.first(), chapters.first()) else {
            return Ok(());
        };
        if !story.visible || !chapter.visible {
            return Ok(());
        }
        let mut paths = public_paths(&story.slug, Some(event.number));
        paths.reverse();
        paths.push("/".to_owned());
        match ctx.ports.page_revalidator.warm(&paths).await {
            Ok(report) if !report.failed.is_empty() => {
                tracing::warn!(failed = ?report.failed, "some warm paths failed");
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(error = %err, "warm failed after revalidate");
            }
        }
        Ok(())
    })
}
