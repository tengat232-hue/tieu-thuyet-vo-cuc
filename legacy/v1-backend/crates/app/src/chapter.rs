//! Chapter use-cases.

use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

use crate::story::get_visible;

pub struct CreateChapterInput {
    pub number: i32,
    pub title: String,
    pub paragraphs: Vec<String>,
}

/// Add a chapter to a story. Owner or admin.
pub async fn create(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    story_id: StoryId,
    input: CreateChapterInput,
) -> Result<Chapter, AppError> {
    let story = db
        .find_story(story_id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;
    story.check_owner(actor)?;

    if input.number < 1 {
        return Err(AppError::BadRequest("số chương phải >= 1".into()));
    }
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(AppError::BadRequest(
            "tiêu đề chương phải từ 1 đến 200 ký tự".into(),
        ));
    }
    if input.paragraphs.is_empty() || input.paragraphs.len() > 500 {
        return Err(AppError::BadRequest(
            "chương phải có từ 1 đến 500 đoạn văn".into(),
        ));
    }
    let paragraphs: Vec<String> = input
        .paragraphs
        .iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if paragraphs.is_empty() {
        return Err(AppError::BadRequest("nội dung chương trống".into()));
    }

    let chapter = db
        .create_chapter(story_id, input.number, title, &paragraphs)
        .await?;
    tracing::info!(
        event = "chapter.create",
        chapter_id = %chapter.id,
        story_id = %story_id,
        "chapter created"
    );
    Ok(chapter)
}

/// List chapters — only when the story is visible to the caller.
pub async fn list(
    db: &Arc<dyn DbAdapter>,
    story_id: StoryId,
    actor: Option<&Actor>,
) -> Result<Vec<Chapter>, AppError> {
    let story = get_visible(db, story_id, actor).await?;
    db.list_chapters(story.id).await
}

/// Full chapter view: chapter + story + paragraphs, with visibility check.
pub async fn get_full(
    db: &Arc<dyn DbAdapter>,
    id: ChapterId,
    actor: Option<&Actor>,
) -> Result<(Chapter, Story, Vec<Paragraph>), AppError> {
    let chapter = db
        .find_chapter(id)
        .await?
        .ok_or_else(|| AppError::NotFound("chương".into()))?;
    let story = get_visible(db, chapter.story_id, actor).await?;
    let paragraphs = db.chapter_paragraphs(chapter.id).await?;
    Ok((chapter, story, paragraphs))
}
