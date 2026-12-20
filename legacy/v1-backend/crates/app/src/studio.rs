//! Author studio: own stories + aggregate stats.

use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

/// Stories owned by the actor (any status), for the studio dashboard.
pub async fn my_stories(db: &Arc<dyn DbAdapter>, actor: &Actor) -> Result<Vec<Story>, AppError> {
    actor.require_role(Role::Author)?;
    db.list_stories_by_author(actor.user_id).await
}

/// Aggregate stats across the actor's stories.
pub struct StudioStats {
    pub total_stories: i64,
    pub total_views: i64,
    pub total_likes: i64,
    pub total_comments: i64,
    pub views_by_day: Vec<DayViews>,
}

pub struct DayViews {
    pub day: String,
    pub views: i64,
}

pub async fn stats(db: &Arc<dyn DbAdapter>, actor: &Actor) -> Result<StudioStats, AppError> {
    actor.require_role(Role::Author)?;
    let stories = db.list_stories_by_author(actor.user_id).await?;
    let mut total_views = 0i64;
    let mut total_likes = 0i64;
    let mut total_comments = 0i64;
    for s in &stories {
        total_views += s.view_count;
        total_likes += db.count_story_likes(s.id).await?;
        total_comments += db.count_story_comments(s.id).await?;
    }
    let views_by_day = db
        .views_by_day(actor.user_id, 30)
        .await?
        .into_iter()
        .map(|(day, views)| DayViews { day, views })
        .collect();
    Ok(StudioStats {
        total_stories: stories.len() as i64,
        total_views,
        total_likes,
        total_comments,
        views_by_day,
    })
}
