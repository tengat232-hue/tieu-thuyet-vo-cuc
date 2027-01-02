//! Catalog search facades (CN-02, built by CT-05).

use kernel::{AppError, Cursor, Page, PageRequest, StoryId, Timestamp};
use sqlx::PgConnection;

use super::read::{Cover, StoryCard, StoryProgress};

/// How long a story is, by published chapters: `short` under 100,
/// `medium` 100 to 500, `long` over 500.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthFilter {
    Short,
    Medium,
    Long,
}

/// The order of a list of stories. `Relevance` is for a search: the best match first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Updated,
    Reads,
    Rating,
    New,
    Relevance,
}

/// What a search asks for. Text without any word finds nothing.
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

/// One found story, as a card. `corrected` is the corrected question that found it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoryHit {
    pub card: StoryCard,
    pub corrected: Option<String>,
}

/// One page of a search. `corrected` is the question that the reader may have meant.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub items: Vec<StoryHit>,
    pub corrected: Option<String>,
    pub next_cursor: Option<Cursor>,
}

/// One entry of the search suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestEntry {
    pub story_id: StoryId,
    pub slug: String,
    pub title: String,
    pub pen_name: String,
    pub total_reads: i64,
    pub cover: Option<Cover>,
}

/// The words of a text, as the search stores and asks them: letters and digits without
/// accents, in small letters.
#[must_use]
pub fn search_words(text: &str) -> Vec<String> {
    crate::parts::search::words(text)
}

/// The words of a question: 1 to 100 characters, at most 8 words.
///
/// # Errors
/// What is wrong with it, for `fields.q`.
pub fn check_question(text: &str) -> Result<Vec<String>, &'static str> {
    crate::parts::search::check_question(text)
}

/// The stories that fit the question, one page of them (CT-05).
///
/// # Errors
/// 422 `catalog.bad_filter` for the text, `pagination.bad_cursor`, or a database error.
pub async fn find_stories(
    conn: &mut PgConnection,
    query: SearchQuery,
    now: Timestamp,
) -> Result<Found, AppError> {
    crate::parts::search::find(conn, &query, now).await
}

/// [`find_stories`] by the clock of this machine, without the corrected question.
///
/// # Errors
/// As [`find_stories`].
pub async fn search(
    conn: &mut PgConnection,
    query: SearchQuery,
) -> Result<Page<StoryHit>, AppError> {
    let found = find_stories(conn, query, Timestamp::now()).await?;
    Ok(Page {
        items: found.items,
        next_cursor: found.next_cursor,
    })
}

/// Visible stories by id, after `after`, at most `limit` and at most 1,000: what the
/// suggestions are built from.
///
/// # Errors
/// A database error.
pub async fn suggest_entries(
    conn: &mut PgConnection,
    after: Option<StoryId>,
    limit: u32,
) -> Result<Vec<SuggestEntry>, AppError> {
    crate::parts::search::suggest_entries(conn, after, limit).await
}
