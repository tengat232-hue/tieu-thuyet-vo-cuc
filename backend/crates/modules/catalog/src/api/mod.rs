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
    chapter_not_found, story_id_by_slug, story_not_found, story_refs,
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

/// One definition per part (CN-02). The built parts, `list` and
/// `story_page`, keep their routes in `module()` below, where the M0
/// routes have always stood; the `list` definition carries only its
/// job and schedule (CT-01, #456).
pub const PARTS: &[ModuleDef] = &[
    crate::parts::list::def(),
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
        let unknown = paragraph_exists(&mut conn, ChapterId::new(), &paragraph).await;
        assert!(!unknown.expect("an answer"));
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
    }

    #[test]
    fn refusals_of_hidden_places() {
        let codes = [story_not_found(), chapter_not_found()].map(|e| (e.status, e.code));
        assert_eq!(
            codes,
            [
                (404, "catalog.story_not_found"),
                (404, "catalog.chapter_not_found")
            ]
        );
    }

    /// Only the current version of a visible chapter counts, and only whole ids.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn paragraphs_of_the_current_version() {
        let t = TestDb::new().await;
        let (story, shown, draft) = (StoryId::new(), ChapterId::new(), ChapterId::new());
        let (old, now, other) = (ChapterId::new(), ChapterId::new(), ChapterId::new());
        sqlx::raw_sql(&format!(
            r#"insert into catalog.author_profiles (user_id, pen_name) values ('{story}', 'Tác Giả');
            insert into catalog.stories
                (id, slug, author_id, title, review_state, published_chapter_count)
            values ('{story}', 'truyen', '{story}', 'Truyện', 'approved', 1);
            insert into catalog.chapters (id, story_id, number, title, state, current_revision_id)
            values ('{shown}', '{story}', 1, 'Một', 'published', '{now}'),
                   ('{draft}', '{story}', null, 'Hai', 'draft', '{other}');
            insert into catalog.chapter_revisions
                (id, chapter_id, revision_no, content, created_by)
            values ('{old}', '{shown}', 1, '{{"version": 1, "blocks": [{{"id": "p0"}}]}}', '{story}'),
                   ('{now}', '{shown}', 2,
                    '{{"version": 1, "blocks": [{{"id": "p1"}}, {{"id": "p2"}}]}}', '{story}'),
                   ('{other}', '{draft}', 1, '{{"version": 1, "blocks": [{{"id": "p1"}}]}}',
                    '{story}');"#
        ))
        .execute(t.db.pool())
        .await
        .expect("a story");
        let mut conn = t.db.pool().acquire().await.expect("a connection");
        for (chapter, paragraph, expected) in [
            (shown, "p1", true),
            (shown, "p2", true),
            (shown, "p0", false),
            (shown, "p", false),
            (shown, "", false),
            (shown, "p1\0", false),
            (draft, "p1", false),
            (ChapterId::new(), "p1", false),
        ] {
            let found = paragraph_exists(&mut conn, chapter, &ParagraphId::new(paragraph)).await;
            assert_eq!(found.expect("an answer"), expected, "{paragraph:?}");
        }
    }
}
