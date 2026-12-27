//! Capabilities: every row of DOMAIN section 4, exactly once.
//! String form is the dotted name; serde uses the same string.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Capability {
    LibraryManage,
    CommentCreate,
    RatingCreate,
    ReportCreate,
    AuthorProfileCreate,
    StoryCreate,
    StoryManageOwn,
    ChapterManageOwn,
    MediaUpload,
    CommentHideOwnStory,
    CommentReplyAsAuthor,
    ModerationQueueView,
    StoryReview,
    ChapterReview,
    StoryHideAny,
    ChapterHideAny,
    CommentHideAny,
    UserView,
    UserSuspend,
    ContentTakedown,
    UserBan,
    UserRolesAssign,
    RoleManage,
    SettingsManage,
    FlagsManage,
    RankingManage,
    AnnouncementManage,
    AuditView,
    AdminDashboardView,
    OwnerTransfer,
}

impl Capability {
    pub const ALL: &[Self] = &[
        Self::LibraryManage,
        Self::CommentCreate,
        Self::RatingCreate,
        Self::ReportCreate,
        Self::AuthorProfileCreate,
        Self::StoryCreate,
        Self::StoryManageOwn,
        Self::ChapterManageOwn,
        Self::MediaUpload,
        Self::CommentHideOwnStory,
        Self::CommentReplyAsAuthor,
        Self::ModerationQueueView,
        Self::StoryReview,
        Self::ChapterReview,
        Self::StoryHideAny,
        Self::ChapterHideAny,
        Self::CommentHideAny,
        Self::UserView,
        Self::UserSuspend,
        Self::ContentTakedown,
        Self::UserBan,
        Self::UserRolesAssign,
        Self::RoleManage,
        Self::SettingsManage,
        Self::FlagsManage,
        Self::RankingManage,
        Self::AnnouncementManage,
        Self::AuditView,
        Self::AdminDashboardView,
        Self::OwnerTransfer,
    ];

    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::LibraryManage => "library.manage",
            Self::CommentCreate => "comment.create",
            Self::RatingCreate => "rating.create",
            Self::ReportCreate => "report.create",
            Self::AuthorProfileCreate => "author.profile.create",
            Self::StoryCreate => "story.create",
            Self::StoryManageOwn => "story.manage.own",
            Self::ChapterManageOwn => "chapter.manage.own",
            Self::MediaUpload => "media.upload",
            Self::CommentHideOwnStory => "comment.hide.own_story",
            Self::CommentReplyAsAuthor => "comment.reply.as_author",
            Self::ModerationQueueView => "moderation.queue.view",
            Self::StoryReview => "story.review",
            Self::ChapterReview => "chapter.review",
            Self::StoryHideAny => "story.hide.any",
            Self::ChapterHideAny => "chapter.hide.any",
            Self::CommentHideAny => "comment.hide.any",
            Self::UserView => "user.view",
            Self::UserSuspend => "user.suspend",
            Self::ContentTakedown => "content.takedown",
            Self::UserBan => "user.ban",
            Self::UserRolesAssign => "user.roles.assign",
            Self::RoleManage => "role.manage",
            Self::SettingsManage => "settings.manage",
            Self::FlagsManage => "flags.manage",
            Self::RankingManage => "ranking.manage",
            Self::AnnouncementManage => "announcement.manage",
            Self::AuditView => "audit.view",
            Self::AdminDashboardView => "admin.dashboard.view",
            Self::OwnerTransfer => "owner.transfer",
        }
    }

    /// Only an account with a confirmed address may use it (¹ in DOMAIN section 4).
    #[must_use]
    pub const fn needs_verified(self) -> bool {
        matches!(
            self,
            Self::CommentCreate
                | Self::RatingCreate
                | Self::ReportCreate
                | Self::AuthorProfileCreate
        )
    }

    /// Only a session with an accepted code may use it: every capability that a reader or
    /// an author does not have. The list names those without a code, so a new capability
    /// asks for one until somebody decides otherwise.
    #[must_use]
    pub const fn needs_mfa(self) -> bool {
        !matches!(
            self,
            Self::LibraryManage
                | Self::CommentCreate
                | Self::RatingCreate
                | Self::ReportCreate
                | Self::AuthorProfileCreate
                | Self::StoryCreate
                | Self::StoryManageOwn
                | Self::ChapterManageOwn
                | Self::MediaUpload
                | Self::CommentHideOwnStory
                | Self::CommentReplyAsAuthor
        )
    }

    const fn bit(self) -> u128 {
        1_u128 << (self as u32)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "library.manage" => Ok(Self::LibraryManage),
            "comment.create" => Ok(Self::CommentCreate),
            "rating.create" => Ok(Self::RatingCreate),
            "report.create" => Ok(Self::ReportCreate),
            "author.profile.create" => Ok(Self::AuthorProfileCreate),
            "story.create" => Ok(Self::StoryCreate),
            "story.manage.own" => Ok(Self::StoryManageOwn),
            "chapter.manage.own" => Ok(Self::ChapterManageOwn),
            "media.upload" => Ok(Self::MediaUpload),
            "comment.hide.own_story" => Ok(Self::CommentHideOwnStory),
            "comment.reply.as_author" => Ok(Self::CommentReplyAsAuthor),
            "moderation.queue.view" => Ok(Self::ModerationQueueView),
            "story.review" => Ok(Self::StoryReview),
            "chapter.review" => Ok(Self::ChapterReview),
            "story.hide.any" => Ok(Self::StoryHideAny),
            "chapter.hide.any" => Ok(Self::ChapterHideAny),
            "comment.hide.any" => Ok(Self::CommentHideAny),
            "user.view" => Ok(Self::UserView),
            "user.suspend" => Ok(Self::UserSuspend),
            "content.takedown" => Ok(Self::ContentTakedown),
            "user.ban" => Ok(Self::UserBan),
            "user.roles.assign" => Ok(Self::UserRolesAssign),
            "role.manage" => Ok(Self::RoleManage),
            "settings.manage" => Ok(Self::SettingsManage),
            "flags.manage" => Ok(Self::FlagsManage),
            "ranking.manage" => Ok(Self::RankingManage),
            "announcement.manage" => Ok(Self::AnnouncementManage),
            "audit.view" => Ok(Self::AuditView),
            "admin.dashboard.view" => Ok(Self::AdminDashboardView),
            "owner.transfer" => Ok(Self::OwnerTransfer),
            other => Err(format!("unknown capability: {other}")),
        }
    }
}

impl Serialize for Capability {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Capability {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_str(&s).map_err(serde::de::Error::custom)
    }
}

/// Bitset of capabilities (30 today, fits u128 with room to grow).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct CapabilitySet(u128);

impl CapabilitySet {
    #[must_use]
    pub const fn contains(&self, cap: Capability) -> bool {
        self.0 & cap.bit() != 0
    }

    pub fn insert(&mut self, cap: Capability) {
        self.0 |= cap.bit();
    }
}

impl FromIterator<Capability> for CapabilitySet {
    fn from_iter<I: IntoIterator<Item = Capability>>(iter: I) -> Self {
        let mut set = Self::default();
        for cap in iter {
            set.insert(cap);
        }
        set
    }
}
