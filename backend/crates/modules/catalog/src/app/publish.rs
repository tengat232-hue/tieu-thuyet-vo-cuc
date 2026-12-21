//! Chapter publishing use case (M0-10 verify stub, DO NOT MERGE).

use kernel::{AppError, BlockDocument, ChapterId, Ctx, FixedClock, RevisionId, StoryId, UserId};
use platform::{Registry, emit};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::api::ChapterRef;
use crate::api::events::ChapterPublishedV1;

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

pub async fn publish_new_chapter(
    conn: &mut PgConnection,
    ctx: &Ctx,
    registry: &Registry,
    story: StoryId,
    title: &str,
    content: BlockDocument,
) -> Result<ChapterRef, AppError> {
    content.validate()?;
    let author_id: Option<Uuid> = sqlx::query_scalar(
        "select author_id from catalog.stories \
         where id = $1 and review_state = 'approved' \
         and published_chapter_count > 0 and deleted_at is null \
         for update",
    )
    .bind(story.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let Some(author_uuid) = author_id else {
        return Err(AppError::not_found("catalog.story_not_found"));
    };

    let next_num: i32 = sqlx::query_scalar(
        "select coalesce(max(number), 0) + 1 from catalog.chapters where story_id = $1",
    )
    .bind(story.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;

    let chapter_id = ChapterId::new();
    let revision_id = RevisionId::new();
    let word_count = i32::try_from(content.word_count()).unwrap_or(i32::MAX);
    let content_json =
        serde_json::to_value(&content).map_err(|e| AppError::internal(anyhow::Error::from(e)))?;

    sqlx::query(
        "insert into catalog.chapters \
         (id, story_id, number, draft_order, title, state, published_at, word_count) \
         values ($1, $2, $3, $3, $4, 'published'::catalog.chapter_state, $5, $6)",
    )
    .bind(chapter_id.as_uuid())
    .bind(story.as_uuid())
    .bind(next_num)
    .bind(title)
    .bind(ctx.now.as_offset())
    .bind(word_count)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    sqlx::query(
        "insert into catalog.chapter_revisions \
         (id, chapter_id, revision_no, content, word_count, created_by) \
         values ($1, $2, 1, $3, $4, $5)",
    )
    .bind(revision_id.as_uuid())
    .bind(chapter_id.as_uuid())
    .bind(&content_json)
    .bind(word_count)
    .bind(author_uuid)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    sqlx::query("update catalog.chapters set current_revision_id = $2 where id = $1")
        .bind(chapter_id.as_uuid())
        .bind(revision_id.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;

    sqlx::query(
        "update catalog.stories \
         set published_chapter_count = published_chapter_count + 1, \
             word_count = word_count + $2, \
             last_chapter_at = $3, \
             updated_at = $3 \
         where id = $1",
    )
    .bind(story.as_uuid())
    .bind(i64::from(word_count))
    .bind(ctx.now.as_offset())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    let number = u32::try_from(next_num).unwrap_or(0);
    let event = ChapterPublishedV1 {
        story_id: story,
        chapter_id,
        number,
        author_id: UserId::from_uuid(author_uuid),
    };
    emit(conn, registry, &FixedClock::new(ctx.now), &event)
        .await
        .map_err(AppError::internal)?;

    Ok(ChapterRef {
        id: chapter_id,
        story_id: story,
        number: Some(number),
        visible: true,
    })
}
