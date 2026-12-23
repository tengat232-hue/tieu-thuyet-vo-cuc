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

fn retry(e: impl std::fmt::Display) -> JobError {
    JobError::Retry(anyhow::anyhow!("{e}"))
}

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

        // Read everything first; the connection goes back before the port is called.
        let mut conn = ctx.db.pool().acquire().await.map_err(retry)?;
        let chapter = crate::api::chapter_refs(&mut conn, &[event.chapter_id])
            .await
            .map_err(retry)?
            .into_iter()
            .next();
        let story = crate::api::story_refs(&mut conn, &[event.story_id])
            .await
            .map_err(retry)?
            .into_iter()
            .next();
        let number = chapter
            .as_ref()
            .and_then(|c| c.number)
            .unwrap_or(event.number);
        let mut neighbours: Vec<(kernel::ChapterId, i32)> = Vec::new();
        if story.is_some() {
            for sql in [
                "select id, number from catalog.chapters where story_id = $1 and state = 'published' \
                 and number < $2 order by number desc limit 1",
                "select id, number from catalog.chapters where story_id = $1 and state = 'published' \
                 and number > $2 order by number limit 1",
            ] {
                neighbours.extend(
                    sqlx::query_as::<_, (kernel::ChapterId, i32)>(sql)
                        .bind(event.story_id)
                        .bind(i32::try_from(number).unwrap_or(i32::MAX))
                        .fetch_optional(&mut *conn)
                        .await
                        .map_err(retry)?,
                );
            }
        }
        drop(conn);

        let mut tags = vec![CacheTag::Chapter(event.chapter_id)];
        tags.extend(neighbours.iter().map(|(id, _)| CacheTag::Chapter(*id)));
        tags.extend([CacheTag::Story(event.story_id), CacheTag::Home, CacheTag::Latest]);
        ctx.ports
            .page_revalidator
            .revalidate(&tags)
            .await
            .map_err(map_port_error)?;

        let mut paths = Vec::new();
        let mut may_be_gone = Vec::new();
        if let Some(story) = &story {
            let page = |n: String| format!("/truyen/{}/chuong-{n}", story.slug);
            let own = page(number.to_string());
            if !story.visible || !chapter.as_ref().is_some_and(|c| c.visible) {
                may_be_gone.push(own.clone());
            }
            paths.push(own);
            paths.extend(neighbours.iter().map(|(_, n)| page(n.to_string())));
            paths.push(format!("/truyen/{}", story.slug));
            if !story.visible {
                may_be_gone.clone_from(&paths);
            }
        }
        paths.push("/".to_owned());
        let report = ctx
            .ports
            .page_revalidator
            .warm(&paths)
            .await
            .map_err(map_port_error)?;
        let failed: Vec<_> = report
            .failed
            .into_iter()
            .filter(|(path, status)| !(matches!(status, 404 | 410) && may_be_gone.contains(path)))
            .collect();
        if !failed.is_empty() {
            tracing::warn!(?failed, "pages could not be warmed");
            return Err(JobError::Retry(anyhow::anyhow!("not warmed: {failed:?}")));
        }
        Ok(())
    })
}
