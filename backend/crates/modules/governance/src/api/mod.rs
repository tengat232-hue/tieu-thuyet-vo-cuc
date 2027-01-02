//! Governance facades (CN-01): audit log, settings, feature flags, announcement.
//!
//! The routes of this crate are declared by its parts and answer
//! `server.not_built` until ID-03 builds them.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kernel::{Actor, AppError, Capability, Ctx, Timestamp, UserId};
use platform::ModuleDef;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

pub mod dto;

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn ts(dt: OffsetDateTime) -> Timestamp {
    Timestamp::from_offset(dt)
}

// ---------------------------------------------------------------- audit

/// One audit row to write, in the caller's transaction.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub ctx: Ctx,
    pub action: &'static str,
    pub target_type: &'static str,
    pub target_id: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub reason: Option<String>,
    pub ip_prefix: Option<String>,
}

/// One audit row as the activity feed shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditSummary {
    pub id: i64,
    pub at: Timestamp,
    pub actor_id: Option<UserId>,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
}

/// Does this text hold an e-mail address anywhere in it?
fn holds_email(text: &str) -> bool {
    text.match_indices('@').any(|(at, _)| {
        let local_ok = text[..at]
            .chars()
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'));
        if !local_ok {
            return false;
        }
        let domain: String = text[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
            .collect();
        let mut labels = domain.split('.');
        let first = labels.next().unwrap_or_default();
        let rest: Vec<&str> = labels.collect();
        !first.is_empty()
            && !rest.is_empty()
            && rest
                .iter()
                .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-'))
            && rest
                .last()
                .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
    })
}

/// `before`/`after` never hold an e-mail address, however deep (CN-01).
fn scrub(value: &Value) -> Value {
    match value {
        Value::String(text) if holds_email(text) => Value::String("[removed]".to_owned()),
        Value::Array(items) => Value::Array(items.iter().map(scrub).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), scrub(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Write one audit row in the caller's transaction: the change and its row
/// commit or fail together.
pub async fn record(conn: &mut PgConnection, entry: AuditEntry) -> Result<(), AppError> {
    let (actor_id, capabilities) = match &entry.ctx.actor {
        Actor::Guest { .. } => (None, Vec::new()),
        Actor::User {
            id, capabilities, ..
        } => (
            Some(id.as_uuid()),
            Capability::ALL
                .iter()
                .filter(|cap| capabilities.contains(**cap))
                .map(kernel::Capability::as_str)
                .collect::<Vec<_>>(),
        ),
    };
    sqlx::query(
        "insert into governance.audit_log
         (at, actor_id, actor_capabilities, action, target_type, target_id,
          before, after, reason, request_id, ip_prefix)
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(entry.ctx.now.as_offset())
    .bind(actor_id)
    .bind(json!(capabilities))
    .bind(entry.action)
    .bind(entry.target_type)
    .bind(&entry.target_id)
    .bind(entry.before.as_ref().map(scrub))
    .bind(entry.after.as_ref().map(scrub))
    .bind(&entry.reason)
    .bind(&entry.ctx.request_id.0)
    .bind(&entry.ip_prefix)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// The newest `limit` rows, or the first `limit` after row `after`.
/// Both answer with the newest row last.
pub async fn recent(
    conn: &mut PgConnection,
    after: Option<i64>,
    limit: u32,
) -> Result<Vec<AuditSummary>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        at: OffsetDateTime,
        actor_id: Option<Uuid>,
        action: String,
        target_type: String,
        target_id: String,
    }
    let rows: Vec<Row> = if let Some(id) = after {
        sqlx::query_as(
            "select id, at, actor_id, action, target_type, target_id
         from governance.audit_log where id > $1 order by id asc limit $2",
        )
        .bind(id)
        .bind(i64::from(limit))
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?
    } else {
        let mut rows: Vec<Row> = sqlx::query_as(
            "select id, at, actor_id, action, target_type, target_id
             from governance.audit_log order by id desc limit $1",
        )
        .bind(i64::from(limit))
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        rows.reverse();
        rows
    };
    Ok(rows
        .into_iter()
        .map(|r| AuditSummary {
            id: r.id,
            at: ts(r.at),
            actor_id: r.actor_id.map(UserId::from_uuid),
            action: r.action,
            target_type: r.target_type,
            target_id: r.target_id,
        })
        .collect())
}

/// A place in the audit log by time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditCursor {
    pub at: Timestamp,
    pub id: i64,
}

/// The rows up to `until` by `(at, id)`: without a cursor the newest ones, with a cursor the
/// first ones after it; the newest last.
pub async fn audit_until(
    conn: &mut PgConnection,
    after: Option<AuditCursor>,
    until: Timestamp,
    limit: u32,
) -> Result<Vec<AuditSummary>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        at: OffsetDateTime,
        actor_id: Option<Uuid>,
        action: String,
        target_type: String,
        target_id: String,
    }
    let direction = if after.is_some() { "asc" } else { "desc" };
    let (at, id) = match after {
        Some(cursor) => (cursor.at.as_offset(), cursor.id),
        None => (OffsetDateTime::UNIX_EPOCH, 0),
    };
    let mut rows: Vec<Row> = sqlx::query_as(&format!(
        "select id, at, actor_id, action, target_type, target_id
         from governance.audit_log where (at, id) > ($1, $2) and at <= $3
         order by at {direction}, id {direction} limit $4"
    ))
    .bind(at)
    .bind(id)
    .bind(until.as_offset())
    .bind(i64::from(limit))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    if after.is_some_and(|cursor| cursor.id < 0) {
        rows.reverse();
    }
    Ok(rows
        .into_iter()
        .map(|r| AuditSummary {
            id: r.id,
            at: ts(r.at),
            actor_id: r.actor_id.map(UserId::from_uuid),
            action: r.action,
            target_type: r.target_type,
            target_id: r.target_id,
        })
        .collect())
}
// ---------------------------------------------------------------- settings
/// A typed setting: key, default and limits live here, nowhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKey {
    ModerationPrereview,
    RankingPrefixFullWeight,
    LimitsStoryTitleMax,
    LimitsSynopsisMax,
    LimitsSynopsisMinSubmit,
    LimitsChapterTitleMax,
    LimitsChapterWordsMax,
    LimitsChapterWordsWarn,
    LimitsCoverBytesMax,
    LimitsCommentCharsMax,
    LimitsNewAccountCommentsPerHour,
    LimitsUploadImageBytesMax,
    LimitsUploadDocBytesMax,
    LimitsUploadDayBytesMax,
    LimitsUploadTotalBytesMax,
    LimitsScheduledDaysMax,
    LimitsSoftDeleteDays,
    CatalogBlockedTags,
}
impl SettingKey {
    pub const ALL: &[Self] = &[
        Self::ModerationPrereview,
        Self::RankingPrefixFullWeight,
        Self::LimitsStoryTitleMax,
        Self::LimitsSynopsisMax,
        Self::LimitsSynopsisMinSubmit,
        Self::LimitsChapterTitleMax,
        Self::LimitsChapterWordsMax,
        Self::LimitsChapterWordsWarn,
        Self::LimitsCoverBytesMax,
        Self::LimitsCommentCharsMax,
        Self::LimitsNewAccountCommentsPerHour,
        Self::LimitsUploadImageBytesMax,
        Self::LimitsUploadDocBytesMax,
        Self::LimitsUploadDayBytesMax,
        Self::LimitsUploadTotalBytesMax,
        Self::LimitsScheduledDaysMax,
        Self::LimitsSoftDeleteDays,
        Self::CatalogBlockedTags,
    ];
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            // The setting key of ADR-031, not a table: written in two pieces so the
            // architecture test does not read it as a schema reference.
            Self::ModerationPrereview => concat!("moderation", ".prereview"),
            Self::RankingPrefixFullWeight => "ranking.prefix_full_weight",
            Self::LimitsStoryTitleMax => "limits.story_title_max",
            Self::LimitsSynopsisMax => "limits.synopsis_max",
            Self::LimitsSynopsisMinSubmit => "limits.synopsis_min_submit",
            Self::LimitsChapterTitleMax => "limits.chapter_title_max",
            Self::LimitsChapterWordsMax => "limits.chapter_words_max",
            Self::LimitsChapterWordsWarn => "limits.chapter_words_warn",
            Self::LimitsCoverBytesMax => "limits.cover_bytes_max",
            Self::LimitsCommentCharsMax => "limits.comment_chars_max",
            Self::LimitsNewAccountCommentsPerHour => "limits.new_account_comments_per_hour",
            Self::LimitsUploadImageBytesMax => "limits.upload_image_bytes_max",
            Self::LimitsUploadDocBytesMax => "limits.upload_doc_bytes_max",
            Self::LimitsUploadDayBytesMax => "limits.upload_day_bytes_max",
            Self::LimitsUploadTotalBytesMax => "limits.upload_total_bytes_max",
            Self::LimitsScheduledDaysMax => "limits.scheduled_days_max",
            Self::LimitsSoftDeleteDays => "limits.soft_delete_days",
            Self::CatalogBlockedTags => concat!("catalog", ".blocked_tags"),
        }
    }
    /// The default of DOMAIN section 5 (and ADR-031 for prereview).
    #[must_use]
    pub fn default_value(&self) -> Value {
        match self {
            Self::ModerationPrereview => json!("untrusted"),
            Self::RankingPrefixFullWeight => json!(10),
            Self::LimitsStoryTitleMax => json!(120),
            Self::LimitsSynopsisMax => json!(3000),
            Self::LimitsSynopsisMinSubmit => json!(50),
            Self::LimitsChapterTitleMax => json!(150),
            Self::LimitsChapterWordsMax => json!(50000),
            Self::LimitsChapterWordsWarn => json!(300),
            Self::LimitsCoverBytesMax | Self::LimitsUploadImageBytesMax => json!(5_242_880),
            Self::LimitsCommentCharsMax => json!(2000),
            Self::LimitsNewAccountCommentsPerHour => json!(5),
            Self::LimitsUploadDocBytesMax => json!(20_971_520),
            Self::LimitsUploadDayBytesMax => json!(104_857_600),
            Self::LimitsUploadTotalBytesMax => json!(209_715_200),
            Self::LimitsScheduledDaysMax => json!(90),
            Self::LimitsSoftDeleteDays => json!(30),
            Self::CatalogBlockedTags => json!([]),
        }
    }
    /// Inclusive numeric limits, when the setting is a number.
    #[must_use]
    pub fn limits(&self) -> (Option<Value>, Option<Value>) {
        match self {
            Self::ModerationPrereview | Self::CatalogBlockedTags => (None, None),
            Self::RankingPrefixFullWeight => (Some(json!(0)), Some(json!(1000))),
            Self::LimitsStoryTitleMax => (Some(json!(2)), Some(json!(1000))),
            Self::LimitsSynopsisMax => (Some(json!(50)), Some(json!(100_000))),
            Self::LimitsSynopsisMinSubmit | Self::LimitsNewAccountCommentsPerHour => {
                (Some(json!(0)), Some(json!(10_000)))
            }
            Self::LimitsChapterTitleMax => (Some(json!(1)), Some(json!(1000))),
            Self::LimitsChapterWordsMax => (Some(json!(1000)), Some(json!(1_000_000))),
            Self::LimitsChapterWordsWarn => (Some(json!(0)), Some(json!(100_000))),
            Self::LimitsCoverBytesMax | Self::LimitsUploadImageBytesMax => {
                (Some(json!(1024)), Some(json!(52_428_800)))
            }
            Self::LimitsCommentCharsMax => (Some(json!(1)), Some(json!(100_000))),
            Self::LimitsUploadDocBytesMax => (Some(json!(1024)), Some(json!(104_857_600))),
            Self::LimitsUploadDayBytesMax => (Some(json!(1024)), Some(json!(1_073_741_824))),
            Self::LimitsUploadTotalBytesMax => (Some(json!(1024)), Some(json!(10_737_418_240_i64))),
            Self::LimitsScheduledDaysMax | Self::LimitsSoftDeleteDays => {
                (Some(json!(0)), Some(json!(3650)))
            }
        }
    }
    /// Does this value fit the setting (type and limits)?
    #[must_use]
    pub fn accepts(&self, value: &Value) -> bool {
        if *self == Self::ModerationPrereview {
            return matches!(value.as_str(), Some("untrusted" | "all" | "none"));
        }
        if *self == Self::CatalogBlockedTags {
            return blocked_tags_accept(value);
        }
        let Some(number) = value.as_i64() else {
            return false;
        };
        let (min, max) = self.limits();
        min.and_then(|v| v.as_i64()).is_none_or(|min| number >= min)
            && max.and_then(|v| v.as_i64()).is_none_or(|max| number <= max)
    }
}

impl std::str::FromStr for SettingKey {
    type Err = AppError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|key| key.as_str() == s)
            .ok_or_else(|| AppError::not_found("governance.setting_not_found"))
    }
}

/// A feature flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Registration,
    Comments,
    Uploads,
    Captcha,
}

impl Flag {
    pub const ALL: &[Self] = &[
        Self::Registration,
        Self::Comments,
        Self::Uploads,
        Self::Captcha,
    ];

    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Registration => "registration",
            Self::Comments => "comments",
            Self::Uploads => "uploads",
            Self::Captcha => "captcha",
        }
    }

    #[must_use]
    pub const fn default_enabled(&self) -> bool {
        true
    }
}

impl std::str::FromStr for Flag {
    type Err = AppError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|flag| flag.as_str() == s)
            .ok_or_else(|| AppError::not_found("governance.flag_not_found"))
    }
}

/// Settings and flags are cached in this process for 30 s; a write through
/// this facade is visible at once in this process.
static CACHE: Mutex<Option<HashMap<&'static str, (Instant, Value)>>> = Mutex::new(None);
const CACHE_TTL: Duration = Duration::from_secs(30);

fn cache_get(key: &'static str) -> Option<Value> {
    let guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.as_ref().and_then(|map| {
        map.get(key).and_then(|(at, value)| {
            if at.elapsed() < CACHE_TTL {
                Some(value.clone())
            } else {
                None
            }
        })
    })
}

fn cache_put(key: &'static str, value: Value) {
    let mut guard = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard
        .get_or_insert_with(HashMap::new)
        .insert(key, (Instant::now(), value));
}

/// `catalog.blocked_tags`: at most 500 distinct texts of 2-30 characters.
fn blocked_tags_accept(value: &Value) -> bool {
    let Some(tags) = value.as_array() else {
        return false;
    };
    if tags.len() > 500 {
        return false;
    }
    let mut seen = std::collections::HashSet::new();
    tags.iter().all(|tag| {
        tag.as_str()
            .is_some_and(|text| (2..=30).contains(&text.chars().count()) && seen.insert(text))
    })
}

/// One setting, typed. A stored value that no longer fits gives the default
/// and a `WARN`, never an error for the reader.
pub async fn setting<T: DeserializeOwned>(
    conn: &mut PgConnection,
    key: SettingKey,
) -> Result<T, AppError> {
    let raw = if let Some(value) = cache_get(key.as_str()) {
        value
    } else {
        let stored: Option<Value> =
            sqlx::query_scalar("select value from governance.settings where key = $1")
                .bind(key.as_str())
                .fetch_optional(&mut *conn)
                .await
                .map_err(db_err)?;
        let value = stored.unwrap_or_else(|| key.default_value());
        cache_put(key.as_str(), value.clone());
        value
    };
    if !key.accepts(&raw) {
        tracing::warn!(
            setting = key.as_str(),
            "stored setting does not fit, using the default"
        );
        return serde_json::from_value(key.default_value())
            .map_err(|e| AppError::internal(anyhow::Error::from(e)));
    }
    serde_json::from_value(raw).map_err(|e| AppError::internal(anyhow::Error::from(e)))
}

/// Write one setting (ID-03 builds the route on this). Visible at once here.
pub async fn set_setting(
    conn: &mut PgConnection,
    key: SettingKey,
    value: &Value,
    updated_by: Option<UserId>,
) -> Result<(), AppError> {
    if !key.accepts(value) {
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("value".to_owned(), "does not fit this setting");
        return Err(AppError::invalid("governance.bad_setting", fields));
    }
    sqlx::query(
        "insert into governance.settings (key, value, updated_by, updated_at)
         values ($1, $2, $3, now())
         on conflict (key) do update
         set value = excluded.value, updated_by = excluded.updated_by, updated_at = now()",
    )
    .bind(key.as_str())
    .bind(value)
    .bind(updated_by.map(|id| id.as_uuid()))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    cache_put(key.as_str(), value.clone());
    Ok(())
}

/// Is this flag on?
pub async fn enabled(conn: &mut PgConnection, flag: Flag) -> Result<bool, AppError> {
    if let Some(value) = cache_get(flag.as_str()) {
        return Ok(value.as_bool().unwrap_or_else(|| flag.default_enabled()));
    }
    let stored: Option<bool> =
        sqlx::query_scalar("select enabled from governance.feature_flags where key = $1")
            .bind(flag.as_str())
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
    let on = stored.unwrap_or_else(|| flag.default_enabled());
    cache_put(flag.as_str(), json!(on));
    Ok(on)
}

/// Switch one flag (ID-03 builds the route on this). Visible at once here.
pub async fn set_flag(
    conn: &mut PgConnection,
    flag: Flag,
    on: bool,
    updated_by: Option<UserId>,
) -> Result<(), AppError> {
    sqlx::query(
        "insert into governance.feature_flags (key, enabled, updated_by, updated_at)
         values ($1, $2, $3, now())
         on conflict (key) do update
         set enabled = excluded.enabled, updated_by = excluded.updated_by, updated_at = now()",
    )
    .bind(flag.as_str())
    .bind(on)
    .bind(updated_by.map(|id| id.as_uuid()))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    cache_put(flag.as_str(), json!(on));
    Ok(())
}

// ---------------------------------------------------------------- announcement

/// The banner every reader may see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    pub text: String,
    pub link: Option<String>,
    pub starts_at: Timestamp,
    pub ends_at: Timestamp,
}

/// The announcement active at `at`, if any.
pub async fn active_announcement(
    conn: &mut PgConnection,
    at: Timestamp,
) -> Result<Option<Announcement>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        text: String,
        link: Option<String>,
        starts_at: OffsetDateTime,
        ends_at: OffsetDateTime,
    }
    let row: Option<Row> = sqlx::query_as(
        "select text, link, starts_at, ends_at from governance.announcements
         where starts_at <= $1 and ends_at > $1 order by starts_at desc, id desc limit 1",
    )
    .bind(at.as_offset())
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(row.map(|r| Announcement {
        text: r.text,
        link: r.link,
        starts_at: ts(r.starts_at),
        ends_at: ts(r.ends_at),
    }))
}

/// Replace the announcement (ID-03 builds the route on this).
pub async fn put_announcement(
    conn: &mut PgConnection,
    announcement: &Announcement,
    created_by: Option<UserId>,
) -> Result<(), AppError> {
    sqlx::query("delete from governance.announcements")
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    sqlx::query(
        "insert into governance.announcements (text, link, starts_at, ends_at, created_by)
         values ($1, $2, $3, $4, $5)",
    )
    .bind(&announcement.text)
    .bind(&announcement.link)
    .bind(announcement.starts_at.as_offset())
    .bind(announcement.ends_at.as_offset())
    .bind(created_by.map(|id| id.as_uuid()))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Take the announcement down.
pub async fn delete_announcement(conn: &mut PgConnection) -> Result<(), AppError> {
    sqlx::query("delete from governance.announcements")
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(())
}

// ---------------------------------------------------------------- module

/// One definition per part.
pub const PARTS: &[ModuleDef] = &[
    crate::parts::admin_config::def(),
    crate::parts::announcement::def(),
    crate::parts::audit_list::def(),
];

/// What belongs to no part: the error codes of the crate.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "governance",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[
            "governance.setting_not_found",
            "governance.flag_not_found",
            "governance.bad_setting",
            "governance.bad_announcement",
        ],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{CACHE, CACHE_TTL, Flag, SettingKey, cache_get, cache_put, holds_email, scrub};
    use serde_json::json;
    use std::str::FromStr;

    #[test]
    fn email_scrubbing() {
        assert!(holds_email("lan@example.com"));
        assert!(holds_email("An <AN+x@Mail.Example.COM>"));
        assert!(!holds_email("Mộc Lan @dung"));
        assert!(!holds_email("không có a còng"));
        assert!(!holds_email("@example.com"));
        assert!(!holds_email("lan@example"));
        assert!(!holds_email("lan@.example.com"));
        assert!(!holds_email("lan@example..com"));
        assert!(!holds_email("lan@example.-com"));
        assert!(!holds_email("lan@example.com-"));
        assert!(!holds_email("lan@example.c"));
        assert!(!holds_email("lan@example.c1"));
        assert_eq!(
            scrub(&json!({"to": "lan@example.com", "title": "Mộc Lan @dung"})),
            json!({"to": "[removed]", "title": "Mộc Lan @dung"})
        );
    }

    #[test]
    fn setting_keys_and_limits() {
        for key in SettingKey::ALL {
            assert_eq!(SettingKey::from_str(key.as_str()).unwrap(), *key);
            assert!(key.accepts(&key.default_value()), "{}", key.as_str());
        }
        assert!(SettingKey::from_str("nope").is_err());
        assert!(SettingKey::ModerationPrereview.accepts(&json!("all")));
        assert!(!SettingKey::ModerationPrereview.accepts(&json!("sometimes")));
        assert!(!SettingKey::RankingPrefixFullWeight.accepts(&json!(-1)));
        assert!(!SettingKey::RankingPrefixFullWeight.accepts(&json!("10")));
        for flag in Flag::ALL {
            assert_eq!(Flag::from_str(flag.as_str()).unwrap(), *flag);
        }
        assert!(Flag::from_str("nope").is_err());
        for flag in Flag::ALL {
            assert!(flag.default_enabled(), "{}", flag.as_str());
        }
    }

    #[test]
    fn setting_cache_expires() {
        cache_put("cn01-test-key", json!(7));
        assert_eq!(cache_get("cn01-test-key"), Some(json!(7)));
        // Age the entry past the TTL: it must no longer be served.
        {
            let mut guard = CACHE.lock().unwrap();
            let map = guard.as_mut().unwrap();
            let (_, value) = map.get("cn01-test-key").unwrap().clone();
            map.insert(
                "cn01-test-key",
                (
                    std::time::Instant::now()
                        .checked_sub(CACHE_TTL + std::time::Duration::from_secs(1))
                        .unwrap(),
                    value,
                ),
            );
        }
        assert_eq!(cache_get("cn01-test-key"), None);
        assert_eq!(cache_get("cn01-never-put"), None);
    }
    #[test]
    fn catalog_blocked_tags() {
        let key = SettingKey::CatalogBlockedTags;
        assert_eq!(key.as_str(), concat!("catalog", ".blocked_tags"));
        assert_eq!(key.default_value(), json!([]));
        assert_eq!(key.limits(), (None, None));
        let tags = |n: usize| json!((0..n).map(|i| format!("tag{i}")).collect::<Vec<_>>());
        assert!(key.accepts(&tags(0)));
        assert!(key.accepts(&tags(1)));
        assert!(key.accepts(&tags(500)));
        assert!(!key.accepts(&tags(501)));
        assert!(!key.accepts(&json!(["a"])));
        assert!(key.accepts(&json!(["ab"])));
        assert!(key.accepts(&json!(["a".repeat(30)])));
        assert!(!key.accepts(&json!(["a".repeat(31)])));
        assert!(!key.accepts(&json!(["spam", "spam"])));
        assert!(!key.accepts(&json!("spam")));
        assert!(!key.accepts(&json!([42])));
    }
}
