//! Catalog facades (INTEGRATION section 5.2), split by topic in CN-02:
//! `read`, `search`, `counters`, `review`. The M0 facades keep their
//! paths through the re-exports below. Routes live in the parts.

use platform::ModuleDef;

pub mod counters;
pub mod dto;
pub(crate) mod public;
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

/// Thin doors for the acceptance pack (CT-01).
#[cfg(feature = "testing")]
pub mod testing {
    use kernel::AppError;
    use sqlx::PgConnection;
    use uuid::Uuid;

    pub fn clear_caches() {
        crate::parts::genres::clear_caches();
    }

    pub async fn ensure_tags(
        conn: &mut PgConnection,
        names: &[&str],
    ) -> Result<Vec<Uuid>, AppError> {
        crate::parts::genres::ensure_tags(conn, names).await
    }
}

/// Event types of this crate.
pub mod events {
    use kernel::{ChapterId, Event, StoryId, UserId};
    use serde::{Deserialize, Serialize};
    use uuid::Uuid;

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
        pub old_tag_ids: Vec<Uuid>,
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

const JOBS: &[platform::jobs::JobHandlerDef] =
    &[crate::jobs::JOBS[0], crate::parts::list::REFRESH_JOB];

/// The built parts, the jobs, their subscriptions and the error codes
/// of the crate.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: built_routes,
        openapi: built_openapi,
        jobs: JOBS,
        subscriptions: crate::jobs::SUBSCRIPTIONS,
        schedules: crate::parts::list::SCHEDULES,
        error_codes: &[
            "catalog.bad_filter",
            "story.gone",
            "pagination.bad_cursor",
            "catalog.story_not_found",
            "catalog.chapter_not_found",
            "catalog.bad_slug",
            "catalog.bad_chapter_number",
        ],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use kernel::{
        Actor, ChapterId, Ctx, PageRequest, ParagraphId, RequestId, StoryId, Timestamp, UserId,
    };
    use platform::testing::TestDb;

    use super::*;

    /// Declared in CN-02, built by later modules: every facade that is
    /// not built yet answers `server.not_built`, never a made-up value.
    /// A later module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_facades_answer_not_built() {
        let t = TestDb::new().await;
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        let ctx = Ctx {
            actor: Actor::Guest { device: None },
            request_id: RequestId("cn02-test".to_owned()),
            now: Timestamp::now(),
        };
        let story = StoryId::new();
        let user = UserId::new();
        let paragraph = ParagraphId::new("p1");
        macro_rules! not_built {
            ($call:expr) => {{
                let err = $call.await.expect_err("not built yet");
                assert_eq!((err.status, err.code), (501, "server.not_built"));
            }};
        }
        not_built!(paragraph_exists(&mut conn, ChapterId::new(), &paragraph));
        not_built!(stories_of_author(&mut conn, user, PageRequest::default()));
        not_built!(published_since(&mut conn, Timestamp::now()));
        not_built!(search::search(
            &mut conn,
            SearchQuery {
                text: String::new(),
                genre_slug: None,
                tag_slug: None,
                progress: None,
                length: None,
                sort: SortOrder::Updated,
                page: PageRequest::default(),
            }
        ));
        not_built!(suggest_entries(&mut conn, None, 10));
        not_built!(apply_counter_deltas(&mut conn, &[]));
        not_built!(hot_inputs(&mut conn));
        not_built!(change_author_followers(&mut conn, &[]));
        not_built!(approve_story(&mut conn, &ctx, story));
        not_built!(reject_story(&mut conn, &ctx, story, "reason"));
        not_built!(hide(&mut conn, &ctx, ContentRef::Story(story), "reason"));
        not_built!(restore(&mut conn, &ctx, ContentRef::Story(story)));
        not_built!(takedown(
            &mut conn,
            &ctx,
            ContentRef::Chapter(ChapterId::new()),
            "legal"
        ));
    }
}
