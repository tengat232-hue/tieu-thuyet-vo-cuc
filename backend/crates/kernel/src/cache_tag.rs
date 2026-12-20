//! Cache tags: single source of tag names (INTEGRATION section 8.3).

use crate::{ChapterId, StoryId};
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RankingKind {
    Hot,
    Weekly,
    Monthly,
    AllTime,
    TopRated,
    New,
}

impl RankingKind {
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Hot => "hot",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::AllTime => "all_time",
            Self::TopRated => "top_rated",
            Self::New => "new",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "hot" => Some(Self::Hot),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            "all_time" => Some(Self::AllTime),
            "top_rated" => Some(Self::TopRated),
            "new" => Some(Self::New),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CacheTag {
    Story(StoryId),
    Chapter(ChapterId),
    StoryChapters(StoryId),
    Genre(i16),
    Tag(Uuid),
    Home,
    Rankings(RankingKind),
    Latest,
    Announcement,
}

impl CacheTag {
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "home" => return Some(Self::Home),
            "latest" => return Some(Self::Latest),
            "announcement" => return Some(Self::Announcement),
            _ => {}
        }
        let (prefix, rest) = s.split_once(':')?;
        let parsed = match prefix {
            "story" => StoryId::from_str(rest).ok().map(Self::Story),
            "chapter" => ChapterId::from_str(rest).ok().map(Self::Chapter),
            "story-chapters" => StoryId::from_str(rest).ok().map(Self::StoryChapters),
            "genre" => rest
                .parse::<i16>()
                .ok()
                .filter(|id| *id >= 0)
                .map(Self::Genre),
            "tag" => Uuid::parse_str(rest).ok().map(Self::Tag),
            "rankings" => RankingKind::parse(rest).map(Self::Rankings),
            _ => None,
        }?;
        // Canonical-only (spec criterion 3): one entity, one tag string.
        // Rejects upper-case/braced/urn/hyphen-less UUIDs and genre ids
        // like +7 or 07, which would otherwise alias the canonical tag.
        (parsed.to_string() == s).then_some(parsed)
    }

    #[must_use]
    pub const fn all_patterns() -> &'static [&'static str] {
        &[
            "story:{uuid}",
            "chapter:{uuid}",
            "story-chapters:{uuid}",
            "genre:{id}",
            "tag:{uuid}",
            "home",
            "rankings:{kind}",
            "latest",
            "announcement",
        ]
    }
}

impl fmt::Display for CacheTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Story(id) => write!(f, "story:{id}"),
            Self::Chapter(id) => write!(f, "chapter:{id}"),
            Self::StoryChapters(id) => write!(f, "story-chapters:{id}"),
            Self::Genre(id) => write!(f, "genre:{id}"),
            Self::Tag(id) => write!(f, "tag:{id}"),
            Self::Home => f.write_str("home"),
            Self::Rankings(kind) => write!(f, "rankings:{}", kind.as_str()),
            Self::Latest => f.write_str("latest"),
            Self::Announcement => f.write_str("announcement"),
        }
    }
}
