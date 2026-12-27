//! One case per problem, with a deadline (reference).
#![allow(clippy::pedantic, clippy::nursery)]
#![allow(dead_code)] // MO-01 uses it

use kernel::{AppError, CaseId, ChapterId, CommentId, StoryId, Timestamp, UserId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

macro_rules! words {
    ($name:ident { $($word:ident,)* }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($word,)* }
    };
}

words!(ReasonCode {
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
});
words!(DecisionAction {
    Approve,
    Reject,
    Hide,
    Restore,
    Dismiss,
    Takedown,
});
words!(TargetType {
    Story,
    Chapter,
    Comment,
    User,
});
words!(CaseKind {
    StoryReview,
    ContentReport,
    UserReport,
    Copyright,
});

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

    const fn sla_minutes(self) -> i32 {
        match self {
            Self::Minors | Self::Violence => 120,
            Self::Harassment | Self::Hate | Self::Sexual => 720,
            _ => 1440,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetRef {
    Story(StoryId),
    Chapter(ChapterId),
    Comment(CommentId),
    User(UserId),
}

impl TargetRef {
    #[must_use]
    pub const fn parts(self) -> (&'static str, Uuid) {
        match self {
            Self::Story(id) => ("story", id.as_uuid()),
            Self::Chapter(id) => ("chapter", id.as_uuid()),
            Self::Comment(id) => ("comment", id.as_uuid()),
            Self::User(id) => ("user", id.as_uuid()),
        }
    }

    const fn new(kind: TargetType, id: Uuid) -> Self {
        match kind {
            TargetType::Story => Self::Story(StoryId::from_uuid(id)),
            TargetType::Chapter => Self::Chapter(ChapterId::from_uuid(id)),
            TargetType::Comment => Self::Comment(CommentId::from_uuid(id)),
            TargetType::User => Self::User(UserId::from_uuid(id)),
        }
    }
}

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn read<T: DeserializeOwned>(word: String) -> Result<T, AppError> {
    serde_json::from_value(word.into()).map_err(|e| AppError::internal(e.into()))
}

/// The open case of this target, or a new one. Its deadline only moves earlier.
pub async fn ensure_case(
    conn: &mut PgConnection,
    kind: CaseKind,
    reason: Option<ReasonCode>,
    target: TargetRef,
    reporters: u32,
) -> Result<CaseId, AppError> {
    let (name, of_kind) = match kind {
        CaseKind::StoryReview => ("story_review", 720),
        CaseKind::ContentReport => ("content_report", 1440),
        CaseKind::UserReport => ("user_report", 1440),
        CaseKind::Copyright => ("copyright", 1440),
    };
    let sla = reason.map_or(of_kind, |reason| reason.sla_minutes().min(of_kind));
    let (target_type, target_id) = target.parts();
    let (kind_of_target, id_of_target) = target.parts();
    let there: Option<Uuid> = sqlx::query_scalar(
        "select id from moderation.moderation_cases where target_type = $1 and target_id = $2
             and state in ('open', 'in_review')",
    )
    .bind(kind_of_target)
    .bind(id_of_target)
    .fetch_optional(&mut *conn)
    .await
    .map_err(db_err)?;
    let both = "insert into moderation.moderation_cases as c
             (id, kind, target_type, target_id, sla_minutes, report_count, created_at, due_at)
         values ($1, $2, $3, $4, $5, $6, now(), now() + make_interval(secs =>
             $5 * 60 / (1 + ln(greatest($6, 1)::float8) / ln(2::float8))))
         on conflict (target_type, target_id) where state in ('open', 'in_review') do update
         set sla_minutes = least(c.sla_minutes, excluded.sla_minutes),
             report_count = greatest(c.report_count, excluded.report_count),
             due_at = least(c.due_at, c.created_at + make_interval(secs =>
                 least(c.sla_minutes, excluded.sla_minutes) * 60 / (1 + ln(greatest(
                     c.report_count, excluded.report_count, 1)::float8) / ln(2::float8))))
         returning id";
    let (new, _) = both.split_once("on conflict").expect("two parts");
    let sql = if there.is_some() { both.to_owned() } else { format!("{new} returning id") };
    sqlx::query_scalar(&sql)
    .bind(CaseId::new())
    .bind(name)
    .bind(target_type)
    .bind(target_id)
    .bind(sla)
    .bind(i32::try_from(reporters).unwrap_or(i32::MAX))
    .fetch_one(conn)
    .await
    .map_err(db_err)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseCounts {
    pub open: u32,
    pub overdue: u32,
}

/// How many cases wait, and how many of them too long.
pub async fn open_case_count(conn: &mut PgConnection) -> Result<CaseCounts, AppError> {
    let (open, overdue): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where due_at <= now())
         from moderation.moderation_cases where state in ('open', 'in_review')",
    )
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    Ok(CaseCounts {
        open: u32::try_from(open).unwrap_or(u32::MAX),
        overdue: u32::try_from(overdue).unwrap_or(u32::MAX),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionCursor {
    pub at: Timestamp,
    pub id: CaseId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionSummary {
    pub case_id: CaseId,
    pub at: Timestamp,
    pub target: TargetRef,
    pub action: DecisionAction,
    pub reason: Option<ReasonCode>,
    pub decided_by: Option<UserId>,
}

type DecisionRow = (
    CaseId,
    OffsetDateTime,
    String,
    Uuid,
    String,
    Option<String>,
    Option<UserId>,
);

/// Decisions in the order they were made: the newest ones, or the first ones after a cursor.
pub async fn recent_decisions(
    conn: &mut PgConnection,
    after: Option<DecisionCursor>,
    limit: u32,
) -> Result<Vec<DecisionSummary>, AppError> {
    let order = if after.is_some() { "asc" } else { "desc" };
    let sql = format!(
        "select * from (
             select id, decided_at, target_type, target_id, decision, decision_reason, decided_by
             from moderation.moderation_cases
             where decided_at is not null
                 and ($1::timestamptz is null or (decided_at, id) > ($1, $2))
             order by decided_at {order}, id {order} limit $3) d
         order by decided_at, id"
    );
    let rows: Vec<DecisionRow> = sqlx::query_as(&sql)
        .bind(after.map(|cursor| cursor.at.as_offset()))
        .bind(after.map(|cursor| cursor.id))
        .bind(i64::from(limit))
        .fetch_all(conn)
        .await
        .map_err(db_err)?;
    rows.into_iter()
        .map(
            |(case_id, at, target_type, target_id, action, reason, by)| {
                Ok(DecisionSummary {
                    case_id,
                    at: Timestamp::from_offset(at),
                    target: TargetRef::new(read(target_type)?, target_id),
                    action: read(action)?,
                    reason: reason.map(read).transpose()?,
                    decided_by: by,
                })
            },
        )
        .collect()
}
