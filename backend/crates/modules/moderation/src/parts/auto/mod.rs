//! `auto` part: cases opened by the system, declared only (CN-03); MO-01 builds it.

use axum::Router;
use platform::{AppState, ModuleDef};

#[derive(utoipa::OpenApi)]
#[openapi(info(title = "moderation", version = "0.1.0"))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "moderation",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-03 declared routes of this part answer 501 until MO-01 builds
    /// them; it replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes("moderation").await;
    }
}

/// The kind of a case. Not for other modules: `testing` shows it to the
/// acceptance pack until MO-01 uses it inside this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // MO-01 builds the reports that call this.
pub enum CaseKind {
    StoryReview,
    ContentReport,
    UserReport,
    Copyright,
}

impl CaseKind {
    const fn code(self) -> &'static str {
        match self {
            Self::StoryReview => "story_review",
            Self::ContentReport => "content_report",
            Self::UserReport => "user_report",
            Self::Copyright => "copyright",
        }
    }

    /// The time a case of this kind may wait, in minutes: a story that
    /// waits for its review has 12 hours, every other kind 24.
    const fn sla_minutes(self) -> i32 {
        match self {
            Self::StoryReview => 12 * 60,
            Self::ContentReport | Self::UserReport | Self::Copyright => 24 * 60,
        }
    }
}

/// The one open case of this target, made if there is none. One
/// statement: the partial unique index decides, whatever arrives in
/// parallel. The kind stays the one of the first call; the case stores
/// the shortest SLA of its reasons and the highest number of reporters,
/// and `due_at` is computed from both and `created_at` in the same
/// statement, so the order of the reports does not matter and the
/// deadline only moves earlier. With 0 reporters r is 1.
///
/// # Errors
/// A database error.
#[allow(dead_code)] // MO-01 builds the reports that call this.
pub async fn ensure_case(
    conn: &mut sqlx::PgConnection,
    kind: CaseKind,
    reason: Option<crate::api::ReasonCode>,
    target: crate::api::TargetRef,
    reporters: u32,
) -> Result<kernel::CaseId, kernel::AppError> {
    let sla = reason.map_or(kind.sla_minutes(), |reason| {
        kind.sla_minutes().min(reason.sla_minutes())
    });
    let id: uuid::Uuid = sqlx::query_scalar(
        "insert into moderation.moderation_cases \
             (id, kind, target_type, target_id, sla_minutes, due_at, report_count, \
              created_at) \
         values ($1, $2, $3, $4, $5, \
                 now() + make_interval(secs => \
                     $5::float8 * 60 / (1 + ln(greatest($6, 1)::float8) / ln(2))), \
                 $6, now()) \
         on conflict (target_type, target_id) \
             where state in ('open', 'in_review') \
         do update set \
             sla_minutes = least(moderation.moderation_cases.sla_minutes, \
                                 excluded.sla_minutes), \
             report_count = greatest(moderation.moderation_cases.report_count, \
                                     excluded.report_count), \
             due_at = moderation.moderation_cases.created_at \
                 + make_interval(secs => \
                     least(moderation.moderation_cases.sla_minutes, \
                           excluded.sla_minutes)::float8 * 60 \
                     / (1 + ln(greatest(moderation.moderation_cases.report_count, \
                                        excluded.report_count, 1)::float8) / ln(2))) \
         returning id",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(kind.code())
    .bind(target.target_type())
    .bind(target.target_id())
    .bind(sla)
    .bind(i32::try_from(reporters).unwrap_or(i32::MAX))
    .fetch_one(&mut *conn)
    .await
    .map_err(crate::api::db_err)?;
    Ok(kernel::CaseId::from_uuid(id))
}
