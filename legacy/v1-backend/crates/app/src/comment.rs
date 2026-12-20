//! Comment use-cases (story-level and per-paragraph threads).

use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

use crate::story::get_visible;

fn validate_content(content: &str) -> Result<String, AppError> {
    let v = content.trim();
    if v.is_empty() || v.chars().count() > 2000 {
        return Err(AppError::BadRequest(
            "bình luận phải từ 1 đến 2000 ký tự".into(),
        ));
    }
    Ok(v.to_string())
}

/// Post a comment. Story-level when `paragraph_id` is None.
pub async fn create(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    story_id: StoryId,
    paragraph_id: Option<ParagraphId>,
    parent_id: Option<CommentId>,
    content: &str,
) -> Result<Comment, AppError> {
    let story = get_visible(db, story_id, Some(actor)).await?;
    let content = validate_content(content)?;
    if let Some(pid) = parent_id {
        // Replies must belong to the same story.
        let parent = db
            .find_comment(pid)
            .await?
            .ok_or_else(|| AppError::NotFound("bình luận".into()))?;
        if parent.story_id != story.id {
            return Err(AppError::BadRequest(
                "bình luận cha không thuộc truyện này".into(),
            ));
        }
    }
    db.create_comment(actor.user_id, story.id, paragraph_id, parent_id, &content)
        .await
}

/// Story-level comments (paragraph_id IS NULL).
pub async fn list_story(
    db: &Arc<dyn DbAdapter>,
    story_id: StoryId,
    actor: Option<&Actor>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Comment>, AppError> {
    let story = get_visible(db, story_id, actor).await?;
    db.list_story_comments(story.id, limit.clamp(1, 100), offset.max(0))
        .await
}

/// Comments attached to one paragraph.
pub async fn list_paragraph(
    db: &Arc<dyn DbAdapter>,
    paragraph_id: ParagraphId,
    limit: i64,
    offset: i64,
) -> Result<Vec<Comment>, AppError> {
    db.list_paragraph_comments(paragraph_id, limit.clamp(1, 100), offset.max(0))
        .await
}

/// Hide a comment. Allowed: comment owner, story owner, moderator+.
pub async fn hide(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    comment_id: CommentId,
) -> Result<(), AppError> {
    let comment = db
        .find_comment(comment_id)
        .await?
        .ok_or_else(|| AppError::NotFound("bình luận".into()))?;
    let story = db
        .find_story(comment.story_id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;

    let allowed = comment.user_id == actor.user_id
        || story.author_id == actor.user_id
        || actor.role.satisfies(Role::Moderator);
    if !allowed {
        return Err(AppError::Forbidden);
    }
    db.hide_comment(comment_id).await
}
