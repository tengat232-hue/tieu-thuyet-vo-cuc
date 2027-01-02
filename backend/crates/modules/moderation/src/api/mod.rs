//! Moderation facades (CN-03): every problem is one case with a
//! deadline; MO-01 builds the features. Routes live in the parts.

use kernel::{AppError, CaseId, ChapterId, CommentId, StoryId, Timestamp, UserId};
use platform::ModuleDef;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

pub mod dto;

/// A thin door for the acceptance pack: `ensure_case` and `CaseKind` of
/// the spec, with no logic of their own.
#[cfg(feature = "testing")]
pub mod testing {
    pub use crate::parts::auto::{CaseKind, ensure_case};
}

/// Event types of this crate.
pub mod events {
    use kernel::{CaseId, Event, UserId};
    use serde::{Deserialize, Serialize};
    use uuid::Uuid;

    use super::{DecisionAction, ReasonCode};

    /// What a decision was about.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum DecisionTarget {
        Story,
        Chapter,
        Comment,
        User,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DecisionMadeV1 {
        pub case_id: CaseId,
        pub target_type: DecisionTarget,
        pub target_id: Uuid,
        pub action: DecisionAction,
        pub reason_code: Option<ReasonCode>,
        pub affected_user_id: Option<UserId>,
    }

    impl Event for DecisionMadeV1 {
        const KIND: &'static str = "moderation.decision_made.v1";
    }
}

pub(crate) fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

/// Why content is reported or a decision is taken. `not_ready` and
/// `wrong_info` are for decisions on a story only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReasonCode {
    Spam,
    Harassment,
    Hate,
    Violence,
    Sexual,
    Minors,
    Copyright,
    NotReady,
    WrongInfo,
    Other,
}

impl ReasonCode {
    /// What the author reads.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Spam => "Quảng cáo hoặc nội dung lặp lại",
            Self::Harassment => "Xúc phạm hoặc quấy rối người khác",
            Self::Hate => "Kích động thù ghét",
            Self::Violence => "Bạo lực vượt quá giới hạn cho phép",
            Self::Sexual => "Nội dung tình dục không được phép",
            Self::Minors => "Nội dung gây hại cho trẻ em",
            Self::Copyright => "Có dấu hiệu vi phạm bản quyền",
            Self::NotReady => "Truyện chưa đủ nội dung để đăng",
            Self::WrongInfo => "Tên, bìa, thể loại hoặc giới thiệu chưa đúng với truyện",
            Self::Other => "Vi phạm quy định cộng đồng",
        }
    }

    /// The stored code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Harassment => "harassment",
            Self::Hate => "hate",
            Self::Violence => "violence",
            Self::Sexual => "sexual",
            Self::Minors => "minors",
            Self::Copyright => "copyright",
            Self::NotReady => "not_ready",
            Self::WrongInfo => "wrong_info",
            Self::Other => "other",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        [
            Self::Spam,
            Self::Harassment,
            Self::Hate,
            Self::Violence,
            Self::Sexual,
            Self::Minors,
            Self::Copyright,
            Self::NotReady,
            Self::WrongInfo,
            Self::Other,
        ]
        .into_iter()
        .find(|reason| reason.code() == code)
    }

    /// The time a case with this reason may wait, in minutes
    /// (ALGORITHMS-R1 section 16).
    pub(crate) const fn sla_minutes(self) -> i32 {
        match self {
            Self::Violence | Self::Minors => 2 * 60,
            Self::Harassment | Self::Hate | Self::Sexual => 12 * 60,
            Self::Spam | Self::Copyright | Self::Other => 24 * 60,
            Self::NotReady | Self::WrongInfo => 0,
        }
    }
}

/// What a case is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetRef {
    Story(StoryId),
    Chapter(ChapterId),
    Comment(CommentId),
    User(UserId),
}

impl TargetRef {
    pub(crate) const fn target_type(self) -> &'static str {
        match self {
            Self::Story(_) => "story",
            Self::Chapter(_) => "chapter",
            Self::Comment(_) => "comment",
            Self::User(_) => "user",
        }
    }

    pub(crate) const fn target_id(self) -> Uuid {
        match self {
            Self::Story(id) => id.as_uuid(),
            Self::Chapter(id) => id.as_uuid(),
            Self::Comment(id) => id.as_uuid(),
            Self::User(id) => id.as_uuid(),
        }
    }

    fn from_parts(target_type: &str, target_id: Uuid) -> Result<Self, AppError> {
        // The words live in target_type() alone; a stored word outside
        // the four is corrupt data, not a comment.
        [
            Self::Story(StoryId::from_uuid(target_id)),
            Self::Chapter(ChapterId::from_uuid(target_id)),
            Self::Comment(CommentId::from_uuid(target_id)),
            Self::User(UserId::from_uuid(target_id)),
        ]
        .into_iter()
        .find(|target| target.target_type() == target_type)
        .ok_or_else(|| AppError::internal(anyhow::anyhow!("unknown target type {target_type:?}")))
    }
}

/// What was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionAction {
    Approve,
    Reject,
    Hide,
    Restore,
    Dismiss,
    Takedown,
}

impl DecisionAction {
    fn from_code(code: &str) -> Result<Self, AppError> {
        // The words live in the serde derive alone; a stored word
        // outside them is corrupt data, not a dismissal.
        serde_json::from_value(serde_json::Value::String(code.to_owned()))
            .map_err(|e| AppError::internal(anyhow::Error::from(e)))
    }
}

/// How many cases are open, and how many of them are overdue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseCounts {
    pub open: u32,
    pub overdue: u32,
}

/// Where a page of recent decisions stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionCursor {
    pub at: Timestamp,
    pub id: CaseId,
}

/// One closed case, for the control room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionSummary {
    pub case_id: CaseId,
    pub at: Timestamp,
    pub target: TargetRef,
    pub action: DecisionAction,
    pub reason: Option<ReasonCode>,
    pub decided_by: Option<UserId>,
}

/// Open cases (`open` and `in_review`) and those past their deadline.
///
/// # Errors
/// A database error.
pub async fn open_case_count(conn: &mut PgConnection) -> Result<CaseCounts, AppError> {
    let (open, overdue): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where due_at < now()) \
         from moderation.moderation_cases where state in ('open', 'in_review')",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(CaseCounts {
        open: u32::try_from(open).unwrap_or(0),
        overdue: u32::try_from(overdue).unwrap_or(0),
    })
}

/// The closed cases by `(decided_at, id)`: without a cursor the newest
/// ones, with a cursor the first ones after it; the newest last.
///
/// # Errors
/// A database error.
pub async fn recent_decisions(
    conn: &mut PgConnection,
    after: Option<DecisionCursor>,
    limit: u32,
) -> Result<Vec<DecisionSummary>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        decided_at: time::OffsetDateTime,
        target_type: String,
        target_id: Uuid,
        decision: String,
        decision_reason: Option<String>,
        decided_by: Option<Uuid>,
    }
    let columns = "id, decided_at, target_type::text as target_type, target_id, \
                   decision::text as decision, decision_reason, decided_by";
    let rows: Vec<Row> = if let Some(cursor) = after {
        sqlx::query_as(&format!(
            "select {columns} from moderation.moderation_cases \
             where state in ('resolved', 'dismissed') and decision is not null \
               and (decided_at, id) > ($1, $2) \
             order by decided_at, id limit $3"
        ))
        .bind(cursor.at.as_offset())
        .bind(cursor.id.as_uuid())
        .bind(i64::from(limit))
        .fetch_all(&mut *conn)
        .await
    } else {
        sqlx::query_as(&format!(
            "select {columns} from ( \
                 select * from moderation.moderation_cases \
                 where state in ('resolved', 'dismissed') and decision is not null \
                 order by decided_at desc, id desc limit $1) newest \
             order by decided_at, id"
        ))
        .bind(i64::from(limit))
        .fetch_all(&mut *conn)
        .await
    }
    .map_err(db_err)?;
    rows.into_iter()
        .map(|row| {
            Ok(DecisionSummary {
                case_id: CaseId::from_uuid(row.id),
                at: Timestamp::from_offset(row.decided_at),
                target: TargetRef::from_parts(&row.target_type, row.target_id)?,
                action: DecisionAction::from_code(&row.decision)?,
                reason: row
                    .decision_reason
                    .as_deref()
                    .and_then(ReasonCode::from_code),
                decided_by: row.decided_by.map(UserId::from_uuid),
            })
        })
        .collect()
}

/// The closed cases up to `until` by `(decided_at, id)`: without a cursor
/// the newest ones, with a cursor the first ones after it; the newest last.
///
/// # Errors
/// A database error.
pub async fn decisions_until(
    conn: &mut PgConnection,
    after: Option<DecisionCursor>,
    until: Timestamp,
    limit: u32,
) -> Result<Vec<DecisionSummary>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        decided_at: time::OffsetDateTime,
        target_type: String,
        target_id: Uuid,
        decision: String,
        decision_reason: Option<String>,
        decided_by: Option<Uuid>,
    }
    let direction = if after.is_some() { "asc" } else { "desc" };
    let (at, id) = match after {
        Some(cursor) => (cursor.at.as_offset(), cursor.id.as_uuid()),
        None => (time::OffsetDateTime::UNIX_EPOCH, Uuid::nil()),
    };
    let mut rows: Vec<Row> = sqlx::query_as(&format!(
        "select id, decided_at, target_type, target_id, decision, decision_reason, decided_by \
         from moderation.moderation_cases \
         where state in ('resolved', 'dismissed') and decision is not null \
           and (decided_at, id) > ($1, $2) and decided_at <= $3 \
         order by decided_at {direction}, id {direction} limit $4"
    ))
    .bind(at)
    .bind(id)
    .bind(until.as_offset())
    .bind(i64::from(limit))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    if after.is_none() {
        rows.reverse();
    }
    rows.into_iter()
        .map(|row| {
            let reason = row.decision_reason.as_deref();
            Ok(DecisionSummary {
                case_id: CaseId::from_uuid(row.id),
                at: Timestamp::from_offset(row.decided_at),
                target: TargetRef::from_parts(&row.target_type, row.target_id)?,
                action: DecisionAction::from_code(&row.decision)?,
                reason: reason.and_then(ReasonCode::from_code),
                decided_by: row.decided_by.map(UserId::from_uuid),
            })
        })
        .collect()
}

/// One definition per part (CN-03).
pub const PARTS: &[ModuleDef] = &[
    crate::parts::reports::def(),
    crate::parts::auto::def(),
    crate::parts::queue::def(),
    crate::parts::decide::def(),
    crate::parts::sanctions::def(),
];

/// What belongs to no part.
#[must_use]
pub const fn module() -> ModuleDef {
    ModuleDef {
        name: "moderation",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &["moderation.case_claimed"],
        background: &[],
    }
}
