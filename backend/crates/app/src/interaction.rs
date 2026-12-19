//! Social interactions: likes, star ratings, favorites.

use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

use crate::story::get_visible;

/// Like a story. Duplicate likes → 409.
pub async fn like(db: &Arc<dyn DbAdapter>, actor: &Actor, story_id: StoryId) -> Result<i64, AppError> {
    let story = get_visible(db, story_id, Some(actor)).await?;
    db.like_story(actor.user_id, story.id).await?;
    db.count_story_likes(story.id).await
}

/// Rate a story 1–5 stars (one rating per user, upsert).
pub async fn rate(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    story_id: StoryId,
    stars: i16,
) -> Result<RatingStats, AppError> {
    let story = get_visible(db, story_id, Some(actor)).await?;
    let stars = parse_stars(stars)?;
    db.rate_story(actor.user_id, story.id, stars).await?;
    db.rating_stats(story.id).await
}

/// Add a story to the user's favorites under a named collection.
pub async fn favorite(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    story_id: StoryId,
    collection: &str,
) -> Result<(), AppError> {
    let story = get_visible(db, story_id, Some(actor)).await?;
    let collection = collection.trim();
    if collection.is_empty() || collection.chars().count() > 50 {
        return Err(AppError::BadRequest(
            "tên danh mục yêu thích phải từ 1 đến 50 ký tự".into(),
        ));
    }
    db.add_favorite(actor.user_id, story.id, collection).await
}
