//! `activity`: decisions, audit rows, new chapters and new accounts as one list (ST-02).
//!
//! The cursor holds one place per source. So nothing is lost when two entries have the same
//! time, and a late entry still comes if its own source has not gone past it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::http::Uri;
use catalog::api::{ChapterCursor, PublishedChapter, recent_chapters};
use governance::api::{AuditCursor, AuditSummary, audit_until};
use identity::api::{AccountCursor, NewAccount, recent_accounts};
use kernel::{AppError, Capability, CaseId, ChapterId, Ctx, Cursor, StoryId, Timestamp, UserId};
use moderation::api::{DecisionCursor, DecisionSummary, TargetRef, decisions_until};
use platform::AppState;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::api::dto::{ActivityDto, ActivityItemDto, ActivitySourceDto};
use crate::parts::query::{limit, param};

/// A transaction that commits late, with an earlier time, is not skipped.
const DELAY: Duration = Duration::seconds(2);
const PAGE: u32 = 20;
/// The last second of the year 9999, in microseconds.
const LAST: i64 = 253_402_300_799_000_000;

/// The last entry of a source that was shown: microseconds since 1970, and the id.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Place<I> {
    at: i64,
    id: I,
}

impl<I: Copy> Place<I> {
    fn new(at: Timestamp, id: I) -> Self {
        let micros = at.as_offset().unix_timestamp_nanos().div_euclid(1_000);
        let at = i64::try_from(micros).unwrap_or(0).clamp(0, LAST);
        Self { at, id }
    }

    fn time(self) -> Option<Timestamp> {
        let nanos = i128::from(self.at) * 1_000;
        let known = (0..=LAST).contains(&self.at);
        let at = OffsetDateTime::from_unix_timestamp_nanos(nanos).ok();
        at.filter(|_| known).map(Timestamp::from_offset)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Places {
    decision: Place<Uuid>,
    audit: Place<i64>,
    chapter: Place<Uuid>,
    account: Place<Uuid>,
}

const FIRST: Place<Uuid> = Place {
    at: 0,
    id: Uuid::nil(),
};
/// Before every entry.
const START: Places = Places {
    decision: FIRST,
    audit: Place { at: 0, id: 0 },
    chapter: FIRST,
    account: FIRST,
};

/// The places as the sources want them.
#[derive(Default)]
struct After {
    decision: Option<DecisionCursor>,
    audit: Option<AuditCursor>,
    chapter: Option<ChapterCursor>,
    account: Option<AccountCursor>,
}

impl Places {
    /// `None` when a time is none.
    fn after(&self) -> Option<After> {
        Some(After {
            decision: Some(DecisionCursor {
                at: self.decision.time()?,
                id: CaseId::from_uuid(self.decision.id),
            }),
            audit: Some(AuditCursor {
                at: self.audit.time()?,
                id: self.audit.id,
            }),
            chapter: Some(ChapterCursor {
                at: self.chapter.time()?,
                id: ChapterId::from_uuid(self.chapter.id),
            }),
            account: Some(AccountCursor {
                at: self.account.time()?,
                id: UserId::from_uuid(self.account.id),
            }),
        })
    }

    fn go_past(&mut self, entry: &Entry) {
        match entry {
            Entry::Decision(row) => self.decision = Place::new(row.at, row.case_id.as_uuid()),
            Entry::Audit(row) => self.audit = Place::new(row.at, row.id),
            Entry::Chapter(row) => self.chapter = Place::new(row.at, row.id.as_uuid()),
            Entry::Account(row) => self.account = Place::new(row.at, row.id.as_uuid()),
        }
        // One common place by time.
        let (at, _, _) = entry.key();
        self.decision = Place::new(at, Uuid::max());
        self.audit = Place::new(at, i64::MAX);
        self.chapter = Place::new(at, Uuid::max());
        self.account = Place::new(at, Uuid::max());
    }
}

enum Entry {
    Decision(DecisionSummary),
    Audit(AuditSummary),
    Chapter(PublishedChapter),
    Account(NewAccount),
}

impl Entry {
    /// Time, source, id.
    fn key(&self) -> (Timestamp, u8, u128) {
        match self {
            Self::Decision(row) => (row.at, 0, row.case_id.as_uuid().as_u128()),
            Self::Audit(row) => (row.at, 1, u128::try_from(row.id).unwrap_or(0)),
            Self::Chapter(row) => (row.at, 2, row.id.as_uuid().as_u128()),
            Self::Account(row) => (row.at, 3, row.id.as_uuid().as_u128()),
        }
    }

    fn actor(&self) -> Option<UserId> {
        match self {
            Self::Decision(row) => row.decided_by,
            Self::Audit(row) => row.actor_id,
            Self::Chapter(row) => Some(row.author),
            Self::Account(_) => None,
        }
    }
}

/// The names that the entries of a page need, each kind with one query.
struct Names {
    people: HashMap<UserId, String>,
    stories: HashMap<ChapterId, StoryId>,
    titles: HashMap<StoryId, String>,
}

impl Names {
    async fn load(conn: &mut PgConnection, entries: &[Entry]) -> Result<Self, AppError> {
        let people: BTreeSet<UserId> = entries.iter().filter_map(Entry::actor).collect();
        let people: Vec<UserId> = people.into_iter().collect();
        let (mut stories, mut chapters) = (Vec::new(), Vec::new());
        for entry in entries {
            if let Entry::Decision(row) = entry {
                match row.target {
                    TargetRef::Story(id) => stories.push(id),
                    TargetRef::Chapter(id) => chapters.push(id),
                    TargetRef::Comment(_) | TargetRef::User(_) => {}
                }
            }
        }
        let people = identity::api::users_public(conn, &people).await?;
        let chapters = catalog::api::chapter_refs(conn, &chapters).await?;
        stories.extend(chapters.iter().map(|chapter| chapter.story_id));
        let titles = catalog::api::story_refs(conn, &stories).await?;
        Ok(Self {
            people: people
                .into_iter()
                .map(|person| (person.id, person.display_name))
                .collect(),
            stories: chapters
                .into_iter()
                .map(|chapter| (chapter.id, chapter.story_id))
                .collect(),
            titles: titles
                .into_iter()
                .map(|story| (story.id, story.title))
                .collect(),
        })
    }

    fn title(&self, target: TargetRef) -> Option<String> {
        let story = match target {
            TargetRef::Story(id) => id,
            TargetRef::Chapter(id) => *self.stories.get(&id).filter(|_| false)?,
            TargetRef::Comment(_) | TargetRef::User(_) => return None,
        };
        self.titles.get(&story).cloned()
    }

    /// Only what everybody with this right may know: no address, no note, no target id.
    fn item(&self, entry: Entry) -> Result<ActivityItemDto, AppError> {
        let actor = entry.actor().and_then(|id| self.people.get(&id).cloned());
        Ok(match entry {
            Entry::Decision(row) => ActivityItemDto {
                source: ActivitySourceDto::Decision,
                id: row.case_id.to_string(),
                at: row.at,
                actor,
                action: word(&row.action)?,
                title: self.title(row.target),
            },
            Entry::Audit(row) => ActivityItemDto {
                source: ActivitySourceDto::Audit,
                id: row.id.to_string(),
                at: row.at,
                actor,
                action: row.action,
                title: None,
            },
            Entry::Chapter(row) => ActivityItemDto {
                source: ActivitySourceDto::Chapter,
                id: row.id.to_string(),
                at: row.at,
                actor,
                action: "published".to_owned(),
                title: Some(row.story_title),
            },
            Entry::Account(row) => ActivityItemDto {
                source: ActivitySourceDto::Account,
                id: row.id.to_string(),
                at: row.at,
                actor: Some(row.display_name),
                action: "registered".to_owned(),
                title: None,
            },
        })
    }
}

/// The word that the database holds.
fn word<T: Serialize>(action: &T) -> Result<String, AppError> {
    let value = serde_json::to_value(action);
    let value = value.map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    Ok(value.as_str().unwrap_or_default().to_owned())
}

/// One page, the newest entry last.
pub async fn page(state: &AppState, ctx: &Ctx, uri: &Uri) -> Result<ActivityDto, AppError> {
    let limit = limit(uri, PAGE)?;
    let asked = match param(uri, "after") {
        None => None,
        Some(text) => {
            let cursor = Cursor::from_raw(&text);
            let places: Places = cursor.decode()?;
            let after = places.after();
            let bad = || AppError::invalid("pagination.bad_cursor", BTreeMap::new());
            Some((places, after.ok_or_else(bad)?))
        }
    };
    let until = Timestamp::from_offset(ctx.now.as_offset() - DELAY);
    let audit = ctx.actor.can(Capability::AuditView);
    let newest = asked.is_none();
    let (mut places, after) = asked.unwrap_or((START, After::default()));

    let mut conn = state.db.acquire().await?;
    let mut entries = Vec::new();
    let rows = decisions_until(&mut conn, after.decision, until, limit).await?;
    entries.extend(rows.into_iter().map(Entry::Decision));
    if audit {
        let rows = audit_until(&mut conn, after.audit, until, limit).await?;
        entries.extend(rows.into_iter().map(Entry::Audit));
    } else {
        places.audit = Place::new(until, i64::MAX);
    }
    let rows = recent_chapters(&mut conn, after.chapter, until, limit).await?;
    entries.extend(rows.into_iter().map(Entry::Chapter));
    let rows = recent_accounts(&mut conn, after.account, until, limit).await?;
    entries.extend(rows.into_iter().map(Entry::Account));

    entries.sort_by_key(Entry::key);
    let limit = usize::try_from(limit).unwrap_or(0);
    if newest {
        // What is older than the page is passed as well, so it never comes later.
        let page = entries.split_off(entries.len().saturating_sub(limit));
        for entry in &entries {
            places.go_past(entry);
        }
        entries = page;
    } else {
        entries.truncate(limit);
    }
    for entry in &entries {
        places.go_past(entry);
    }

    let names = Names::load(&mut conn, &entries).await?;
    let items: Result<Vec<_>, AppError> =
        entries.into_iter().map(|entry| names.item(entry)).collect();
    Ok(ActivityDto {
        items: items?,
        next_cursor: Some(Cursor::encode(&places).as_str().to_owned()),
    })
}
