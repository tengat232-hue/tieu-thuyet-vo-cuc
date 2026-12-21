//! Domain events emitted by `catalog` (M0-10 verify stub, DO NOT MERGE).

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
