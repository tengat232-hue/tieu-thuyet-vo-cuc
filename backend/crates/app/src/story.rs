//! Story use-cases. Ownership is enforced here (service layer), not in routes.
//!
//! Admins bypass ownership checks, but every bypass writes an audit log.

use serde_json::json;
use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::{AiProvider, DbAdapter};

use crate::audit::audit;
use crate::moderation::prescreen_story;

pub struct CreateStoryInput {
    pub kind: String,
    pub title: String,
    pub synopsis: String,
    pub cover_url: Option<String>,
    pub primary_genre_id: GenreId,
    pub secondary_genre_ids: Vec<GenreId>,
}

/// Create a draft story. Requires `author` role or higher.
pub async fn create(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    input: CreateStoryInput,
) -> Result<Story, AppError> {
    actor.require_role(Role::Author)?;
    let kind = StoryKind::parse(&input.kind)?;
    let title = StoryTitle::parse(&input.title)?;
    let synopsis = input.synopsis.trim().to_string();
    if synopsis.chars().count() > 5000 {
        return Err(AppError::BadRequest("tóm tắt tối đa 5000 ký tự".into()));
    }
    if input.secondary_genre_ids.len() > 2 {
        return Err(AppError::BadRequest("tối đa 2 thể loại phụ".into()));
    }
    // Validate genres exist (controlled vocabulary).
    let genres = db.list_genres().await?;
    let known: std::collections::HashSet<GenreId> = genres.into_iter().map(|g| g.id).collect();
    if !known.contains(&input.primary_genre_id) {
        return Err(AppError::BadRequest("thể loại chính không tồn tại".into()));
    }
    for gid in &input.secondary_genre_ids {
        if !known.contains(gid) {
            return Err(AppError::BadRequest("thể loại phụ không tồn tại".into()));
        }
    }

    let story = db
        .create_story(
            actor.user_id,
            kind,
            title.as_str(),
            &synopsis,
            input.cover_url.as_deref(),
            input.primary_genre_id,
            &input.secondary_genre_ids,
        )
        .await?;
    tracing::info!(
        event = "story.create",
        story_id = %story.id,
        author_id = %actor.user_id,
        "story created as draft"
    );
    Ok(story)
}

/// Fetch a story honoring the visibility rule: non-approved stories return
/// 404 to the public (no existence leak), visible to owner/mod/admin.
pub async fn get_visible(
    db: &Arc<dyn DbAdapter>,
    id: StoryId,
    actor: Option<&Actor>,
) -> Result<Story, AppError> {
    let story = db
        .find_story(id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;
    if story.is_visible_to(actor) {
        Ok(story)
    } else {
        Err(AppError::NotFound("truyện".into()))
    }
}

pub struct UpdateStoryInput {
    pub title: Option<String>,
    pub synopsis: Option<String>,
    pub cover_url: Option<String>,
}

/// Update a story. Owner or admin (bypass is audited).
pub async fn update(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    id: StoryId,
    input: UpdateStoryInput,
) -> Result<Story, AppError> {
    let story = db
        .find_story(id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;
    let bypassed = actor.is_admin() && story.author_id != actor.user_id;
    story.check_owner(actor)?;

    let title = input
        .title
        .map(|t| StoryTitle::parse(&t).map(|v| v.as_str().to_string()))
        .transpose()?;
    if let Some(ref s) = input.synopsis {
        if s.chars().count() > 5000 {
            return Err(AppError::BadRequest("tóm tắt tối đa 5000 ký tự".into()));
        }
    }

    let updated = db
        .update_story(id, title.as_deref(), input.synopsis.as_deref(), input.cover_url.as_deref())
        .await?;
    if bypassed {
        audit(
            db,
            actor.user_id,
            "story.update.bypass",
            json!({ "story_id": id.to_string() }),
        )
        .await?;
    }
    Ok(updated)
}

/// Submit a draft for moderation: AI pre-screen (advisory) → status `pending`.
pub async fn submit(
    db: &Arc<dyn DbAdapter>,
    ai: &Arc<dyn AiProvider>,
    actor: &Actor,
    id: StoryId,
) -> Result<Story, AppError> {
    let story = db
        .find_story(id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;
    story.check_owner(actor)?;
    if story.status != StoryStatus::Draft && story.status != StoryStatus::Rejected {
        return Err(AppError::BadRequest(
            "chỉ gửi duyệt truyện ở trạng thái nháp hoặc bị từ chối".into(),
        ));
    }

    // AI pre-screen is advisory — a human moderator always decides.
    let verdict = prescreen_story(ai, &story).await?;
    tracing::info!(
        event = "story.submit",
        story_id = %story.id,
        risk_score = verdict.risk_score,
        recommendation = %verdict.recommendation,
        "story submitted for moderation"
    );

    let updated = db.set_story_status(id, StoryStatus::Pending).await?;
    audit(
        db,
        actor.user_id,
        "story.submit",
        json!({ "story_id": id.to_string(), "risk_score": verdict.risk_score }),
    )
    .await?;
    Ok(updated)
}

/// Public listing — approved stories only.
pub async fn list_public(
    db: &Arc<dyn DbAdapter>,
    q: Option<&str>,
    kind: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Story>, AppError> {
    let kind = kind.map(StoryKind::parse).transpose()?;
    let limit = limit.clamp(1, 100);
    let offset = offset.max(0);
    db.list_approved_stories(q, kind, limit, offset).await
}
