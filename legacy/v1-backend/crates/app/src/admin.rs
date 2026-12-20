//! Admin & moderator use-cases.
//!
//! Safety guards (doc 01 §4.11):
//! - Nobody can demote or ban themselves.
//! - The system refuses any operation that would leave zero admins.
//! - Every privileged action writes an audit log.

use serde_json::json;
use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

use crate::audit::audit;

/// List violation reports. Moderator and above.
pub async fn list_reports(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    status: Option<ReportStatus>,
    limit: i64,
    offset: i64,
) -> Result<Vec<Report>, AppError> {
    actor.require_role(Role::Moderator)?;
    db.list_reports(status, limit.clamp(1, 100), offset.max(0)).await
}

/// Resolve actions a moderator may take. `ban_user` is admin-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveAction {
    Dismiss,
    HideContent,
    WarnUser,
    BanUser,
}

impl ResolveAction {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "dismiss" => Ok(ResolveAction::Dismiss),
            "hide_content" => Ok(ResolveAction::HideContent),
            "warn_user" => Ok(ResolveAction::WarnUser),
            "ban_user" => Ok(ResolveAction::BanUser),
            _ => Err(AppError::BadRequest("hành động xử lý không hợp lệ".into())),
        }
    }
}

/// Resolve a report. Moderators can dismiss/hide/warn; only admins can ban.
pub async fn resolve_report(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    report_id: ReportId,
    action: ResolveAction,
) -> Result<Report, AppError> {
    actor.require_role(Role::Moderator)?;
    let report = db
        .find_report(report_id)
        .await?
        .ok_or_else(|| AppError::NotFound("báo cáo".into()))?;

    let new_status = match action {
        ResolveAction::Dismiss => ReportStatus::Dismissed,
        ResolveAction::HideContent | ResolveAction::WarnUser => ReportStatus::Resolved,
        ResolveAction::BanUser => {
            actor.require_role(Role::Admin)?;
            // Only user-targeted reports can trigger a ban here.
            if report.target_type == "user" {
                let target: UserId = report
                    .target_id
                    .parse()
                    .map_err(|_| AppError::BadRequest("target_id không hợp lệ".into()))?;
                ban_user(db, actor, target, None).await?;
            }
            ReportStatus::Resolved
        }
    };

    let resolved = db.resolve_report(report_id, new_status).await?;
    audit(
        db,
        actor.user_id,
        "report.resolve",
        json!({
            "report_id": report_id.to_string(),
            "action": format!("{action:?}"),
        }),
    )
    .await?;
    Ok(resolved)
}

/// List users. Admin only.
pub async fn list_users(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    limit: i64,
    offset: i64,
) -> Result<Vec<User>, AppError> {
    actor.require_role(Role::Admin)?;
    db.list_users(limit.clamp(1, 100), offset.max(0)).await
}

/// Change a user's role. Guards: no self-demotion, never zero admins.
pub async fn set_user_role(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    user_id: UserId,
    role: Role,
) -> Result<User, AppError> {
    actor.require_role(Role::Admin)?;
    if user_id == actor.user_id {
        return Err(AppError::BadRequest("không thể tự thay đổi vai trò của mình".into()));
    }
    let target = db
        .find_user_by_id(user_id)
        .await?
        .ok_or_else(|| AppError::NotFound("người dùng".into()))?;
    if target.role == Role::Admin && role != Role::Admin {
        let admins = db.count_admins().await?;
        if admins <= 1 {
            return Err(AppError::BadRequest(
                "hệ thống phải giữ ít nhất 1 admin".into(),
            ));
        }
    }
    let before = target.role.as_str().to_string();
    let updated = db.update_user_role(user_id, role).await?;
    audit(
        db,
        actor.user_id,
        "user.role.change",
        json!({ "user_id": user_id.to_string(), "before": before, "after": role.as_str() }),
    )
    .await?;
    Ok(updated)
}

/// Ban a user for `days` (None = permanent). Guards: no self-ban.
pub async fn ban_user(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    user_id: UserId,
    days: Option<i64>,
) -> Result<User, AppError> {
    actor.require_role(Role::Admin)?;
    if user_id == actor.user_id {
        return Err(AppError::BadRequest("không thể tự khóa tài khoản của mình".into()));
    }
    let target = db
        .find_user_by_id(user_id)
        .await?
        .ok_or_else(|| AppError::NotFound("người dùng".into()))?;
    if target.role == Role::Admin {
        let admins = db.count_admins().await?;
        if admins <= 1 {
            return Err(AppError::BadRequest(
                "không thể khóa admin cuối cùng của hệ thống".into(),
            ));
        }
    }
    let until = days.map(|d| chrono::Utc::now() + chrono::Duration::days(d.max(1)));
    let updated = db.set_user_ban(user_id, until).await?;
    // Burn every session the user holds.
    db.revoke_all_refresh_tokens(user_id).await?;
    audit(
        db,
        actor.user_id,
        "user.ban",
        json!({ "user_id": user_id.to_string(), "days": days }),
    )
    .await?;
    tracing::info!(
        event = "admin.user.ban",
        target_id = %user_id,
        actor_id = %actor.user_id,
        "user banned"
    );
    Ok(updated)
}
