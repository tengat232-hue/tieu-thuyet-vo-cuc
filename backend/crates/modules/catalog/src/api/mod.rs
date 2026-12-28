//! Catalog facades (INTEGRATION section 5.2), split by topic in CN-02:
//! `read`, `search`, `counters`, `review`. The M0 facades keep their
//! paths through the re-exports below. Routes live in the parts.

use platform::ModuleDef;

pub mod counters;
pub mod dto;
pub mod read;
pub mod review;
pub mod search;

pub use counters::{
    HotInput, StoryCounterDelta, apply_counter_deltas, change_author_followers, hot_inputs,
};
pub use read::{
    AuthorRef, CardAuthor, ChapterListItem, ChapterRef, Cover, ListedStory, PublicChapter,
    PublicStory, StoryCard, StoryProgress, StoryRef, chapter_refs, newest_stories,
    paragraph_exists, public_chapter, public_paths, public_story_by_slug, publish_new_chapter,
    publish_new_chapter_with_event, published_since, stories_of_author, story_cards,
    story_id_by_slug, story_refs,
};
pub use review::{ContentRef, approve_story, hide, reject_story, restore, takedown};
pub use search::{LengthFilter, SearchQuery, SortOrder, StoryHit, SuggestEntry, suggest_entries};

pub(crate) use read::{append_chapter, db_err};

pub use crate::app::add_story::{AddedStory, NewStory, add_story};
pub use crate::app::seed::{SeedManifestEntry, SeedOptions, SeedReport, seed_test_data};

/// Event types of this crate.
pub mod events {
    use kernel::{ChapterId, Event, StoryId, UserId};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ChapterPublishedV1 {
        pub story_id: StoryId,
        pub chapter_id: ChapterId,
        pub number: u32,
        pub author_id: UserId,
    }

    impl Event for ChapterPublishedV1 {
        const KIND: &'static str = "catalog.chapter_published.v1";
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct StorySubmittedV1 {
        pub story_id: StoryId,
        pub author_id: UserId,
        pub needs_review: bool,
    }

    impl Event for StorySubmittedV1 {
        const KIND: &'static str = "catalog.story_submitted.v1";
    }

    /// What changed about a story.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum StoryChange {
        /// A published chapter was edited.
        Chapter,
        /// Cover, synopsis, progress or milestones.
        Card,
        /// Genres or tags.
        Lists,
        Title,
        Slug,
        Visibility,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct StoryChangedV1 {
        pub story_id: StoryId,
        pub change: StoryChange,
        pub chapter_id: Option<ChapterId>,
        pub old_genre_ids: Vec<i16>,
        pub old_tag_ids: Vec<i64>,
    }

    impl Event for StoryChangedV1 {
        const KIND: &'static str = "catalog.story_changed.v1";
    }
}

/// One definition per declared part (CN-02). The built parts, `list`
/// and `story_page`, stand in `module()` below, where the M0 routes have
/// always stood.
pub const PARTS: &[ModuleDef] = &[
    crate::parts::counters::def(),
    crate::parts::genres::def(),
    crate::parts::author::def(),
    crate::parts::studio_story::def(),
    crate::parts::review::def(),
    crate::parts::studio_chapters::def(),
    crate::parts::drafts::def(),
    crate::parts::publish::def(),
    crate::parts::anchors::def(),
    crate::parts::milestones::def(),
    crate::parts::visibility::def(),
    crate::parts::refresh::def(),
    crate::parts::search::def(),
    crate::parts::import::def(),
    crate::parts::export::def(),
];

fn built_routes(router: axum::Router<platform::AppState>) -> axum::Router<platform::AppState> {
    crate::parts::story_page::routes(crate::parts::list::routes(router))
}

fn built_openapi() -> utoipa::openapi::OpenApi {
    let mut doc = crate::parts::list::openapi();
    doc.merge(crate::parts::story_page::openapi());
    doc
}

/// The built parts, the jobs, their subscriptions and the error codes
/// of the crate.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: built_routes,
        openapi: built_openapi,
        jobs: crate::jobs::JOBS,
        subscriptions: crate::jobs::SUBSCRIPTIONS,
        schedules: &[],
        error_codes: &[
            "catalog.story_not_found",
            "catalog.chapter_not_found",
            "catalog.bad_slug",
            "catalog.bad_chapter_number",
        ],
        background: &[],
    }
}
