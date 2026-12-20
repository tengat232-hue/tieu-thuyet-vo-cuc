//! Public rankings.

use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

/// Top stories by view count (approved only).
pub async fn by_views(db: &Arc<dyn DbAdapter>, limit: i64) -> Result<Vec<Story>, AppError> {
    db.top_by_views(limit.clamp(1, 100)).await
}

/// Top stories by rating. `min_ratings` guards against review-buffing.
pub async fn by_ratings(db: &Arc<dyn DbAdapter>, limit: i64) -> Result<Vec<Story>, AppError> {
    const MIN_RATINGS: i64 = 10;
    db.top_by_rating(limit.clamp(1, 100), MIN_RATINGS).await
}
