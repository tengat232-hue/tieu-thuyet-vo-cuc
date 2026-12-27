//! Event types of this crate.

use kernel::{ChapterId, CommentId, Event, StoryId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! event {
    ($name:ident, $kind:literal, { $($field:ident: $type:ty,)* }) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $(pub $field: $type,)* }
        impl Event for $name { const KIND: &'static str = $kind; }
    };
}

event!(CommentCreatedV1, "community.comment_created.v1", {
    comment_id: CommentId, story_id: StoryId, chapter_id: Option<ChapterId>,
    paragraph_id: Option<String>, parent_id: Option<CommentId>, author_id: UserId,
    is_author_reply: bool, first: bool,
});
event!(CommentVisibilityV1, "community.comment_visibility.v1", {
    comment_id: CommentId, story_id: StoryId, chapter_id: Option<ChapterId>,
    paragraph_id: Option<String>, visible: bool,
});
event!(FollowedV1, "community.followed.v1", {
    target_type: FollowTarget, target_id: Uuid, user_id: UserId, followed: bool, first: bool,
});
event!(RatingChangedV1, "community.rating_changed.v1", {
    story_id: StoryId, user_id: UserId, old: Option<u8>, new: Option<u8>, first: bool,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowTarget {
    Story,
    Author,
}
