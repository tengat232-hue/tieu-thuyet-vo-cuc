//! `catalog.revalidate_pages` handler (M0-18).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::{CacheTag, StoryId};
use platform::SubscriptionDef;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::ports::PortError;
use sqlx::PgConnection;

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

        let mut conn = ctx
            .db
            .pool()
            .acquire()
            .await
            .map_err(|e| JobError::Retry(anyhow::Error::from(e)))?;
        let pages = affected_pages(&mut conn, &event)
            .await
            .map_err(JobError::Retry)?;
        drop(conn);

        let paths: Vec<String> = pages.iter().map(|p| p.path.clone()).collect();
        let report = ctx
            .ports
            .page_revalidator
            .warm(&paths)
            .await
            .map_err(map_port_error)?;
        let stale: Vec<(String, u16)> = report
            .failed
            .into_iter()
            .filter(|(path, status)| {
                let gone = pages.iter().any(|p| p.gone && p.path == *path);
                !(gone && matches!(status, 404 | 410))
            })
            .collect();
        if stale.is_empty() {
            return Ok(());
        }
        tracing::warn!(failed = ?stale, "pages not warmed; their cached copies may be stale");
        Err(JobError::Retry(anyhow::anyhow!(
            "{} page(s) not warmed",
            stale.len()
        )))
    })
}

struct Page {
    path: String,
    /// The page must now answer 404 or 410.
    gone: bool,
}

/// Every page whose content changed, from the current state of the database.
async fn affected_pages(
    conn: &mut PgConnection,
    event: &ChapterPublishedV1,
) -> anyhow::Result<Vec<Page>> {
    let home = Page {
        path: "/".to_owned(),
        gone: false,
    };
    let stories = crate::api::story_refs(conn, &[event.story_id]).await?;
    let Some(story) = stories.into_iter().next() else {
        return Ok(vec![home]);
    };
    let chapters = crate::api::chapter_refs(conn, &[event.chapter_id]).await?;
    let chapter = chapters.first();
    let number = chapter.and_then(|c| c.number).unwrap_or(event.number);
    let (prev, next) = published_neighbours(conn, event.story_id, number).await?;

    let chapter_page = |n: u32, gone: bool| Page {
        path: format!("/truyen/{}/chuong-{n}", story.slug),
        gone,
    };
    let mut pages = vec![chapter_page(number, !chapter.is_some_and(|c| c.visible))];
    pages.extend(
        [prev, next]
            .into_iter()
            .flatten()
            .map(|n| chapter_page(n, !story.visible)),
    );
    pages.push(Page {
        path: format!("/truyen/{}", story.slug),
        gone: !story.visible,
    });
    pages.push(home);
    Ok(pages)
}

/// Nearest published chapter numbers around `number` (index `(story_id, number)`).
async fn published_neighbours(
    conn: &mut PgConnection,
    story: StoryId,
    number: u32,
) -> anyhow::Result<(Option<u32>, Option<u32>)> {
    let (prev, next): (Option<i32>, Option<i32>) = sqlx::query_as(
        "select \
           (select max(number) from catalog.chapters \
             where story_id = $1 and state = 'published' and number < $2), \
           (select min(number) from catalog.chapters \
             where story_id = $1 and state = 'published' and number > $2)",
    )
    .bind(story)
    .bind(i32::try_from(number)?)
    .fetch_one(conn)
    .await?;
    let as_u32 = |n: Option<i32>| n.and_then(|n| u32::try_from(n).ok());
    Ok((as_u32(prev), as_u32(next)))
}
