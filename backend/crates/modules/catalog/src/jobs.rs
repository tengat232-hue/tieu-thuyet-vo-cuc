//! `catalog.revalidate_pages` handler (M0-18).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use kernel::{CacheTag, ChapterId, StoryId};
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

        let mut conn = ctx
            .db
            .pool()
            .acquire()
            .await
            .map_err(|e| JobError::Retry(anyhow::Error::from(e)))?;
        let Affected { tags, pages } = affected(&mut conn, &event)
            .await
            .map_err(JobError::Retry)?;
        drop(conn);

        ctx.ports
            .page_revalidator
            .revalidate(&tags)
            .await
            .map_err(map_port_error)?;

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

/// What one publish changed.
struct Affected {
    tags: Vec<CacheTag>,
    pages: Vec<Page>,
}

/// Every tag and page whose content changed, from the current database state.
async fn affected(conn: &mut PgConnection, event: &ChapterPublishedV1) -> anyhow::Result<Affected> {
    let mut tags = vec![CacheTag::Chapter(event.chapter_id)];
    let mut pages = Vec::new();
    let stories = crate::api::story_refs(conn, &[event.story_id]).await?;
    if let Some(story) = stories.into_iter().next() {
        let chapters = crate::api::chapter_refs(conn, &[event.chapter_id]).await?;
        let chapter = chapters.first();
        let number = chapter.and_then(|c| c.number).unwrap_or(event.number);
        let chapter_page = |n: u32, gone: bool| Page {
            path: format!("/truyen/{}/chuong-{n}", story.slug),
            gone,
        };
        pages.push(chapter_page(number, !chapter.is_some_and(|c| c.visible)));
        for (id, n) in published_neighbours(conn, event.story_id, event.number).await? {
            tags.push(CacheTag::Chapter(id));
            pages.push(chapter_page(n, !story.visible));
        }
        pages.push(Page {
            path: format!("/truyen/{}", story.slug),
            gone: !story.visible,
        });
    }
    tags.extend([
        CacheTag::Story(event.story_id),
        CacheTag::Home,
        CacheTag::Latest,
    ]);
    pages.push(Page {
        path: "/".to_owned(),
        gone: false,
    });
    Ok(Affected { tags, pages })
}

/// Nearest published chapters before and after `number`, in that order.
/// Two lookups on the index `(story_id, number)`.
async fn published_neighbours(
    conn: &mut PgConnection,
    story: StoryId,
    number: u32,
) -> anyhow::Result<Vec<(ChapterId, u32)>> {
    let rows: Vec<(uuid::Uuid, i32)> = sqlx::query_as(
        "(select id, number from catalog.chapters \
           where story_id = $1 and state = 'published' and number < $2 \
           order by number desc limit 1) \
         union all \
         (select id, number from catalog.chapters \
           where story_id = $1 and state = 'published' and number > $2 \
           order by number limit 1) \
         order by number",
    )
    .bind(story)
    .bind(i32::try_from(number)?)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(id, n)| Ok((ChapterId::from_uuid(id), u32::try_from(n)?)))
        .collect()
}
