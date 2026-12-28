//! Catalog search facades (CN-02 declared, CT-05 builds).

use kernel::{AppError, Page, PageRequest, StoryId};
use sqlx::PgConnection;

use super::read::{StoryCard, StoryProgress};

/// How long a story is, by published chapters: `short` under 100,
/// `medium` 100 to 500, `long` over 500.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthFilter {
    Short,
    Medium,
    Long,
}

/// The order of a list of stories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Updated,
    Reads,
    Rating,
    New,
}

/// What a search asks for. Empty text with filters is a list.
#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub text: String,
    pub genre_slug: Option<String>,
    pub tag_slug: Option<String>,
    pub progress: Option<StoryProgress>,
    pub length: Option<LengthFilter>,
    pub sort: SortOrder,
    pub page: PageRequest,
}

/// One found story, as a card.
#[derive(Debug, Clone, PartialEq)]
pub struct StoryHit {
    pub card: StoryCard,
}

/// One entry of the search suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestEntry {
    pub story_id: StoryId,
    pub slug: String,
    pub title: String,
    pub pen_name: String,
}

/// Declared in CN-02; CT-05 builds it.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn search(
    _conn: &mut PgConnection,
    _query: SearchQuery,
) -> Result<Page<StoryHit>, AppError> {
    std::future::ready(Err(platform::not_built("catalog.search"))).await
}

/// Declared in CN-02; CT-05 builds it. Entries after `after`, at most
/// `limit`, in a stable order for building a suggestion index.
///
/// # Errors
/// Always `server.not_built` until then.
pub async fn suggest_entries(
    _conn: &mut PgConnection,
    _after: Option<StoryId>,
    _limit: u32,
) -> Result<Vec<SuggestEntry>, AppError> {
    std::future::ready(Err(platform::not_built("catalog.search"))).await
}
