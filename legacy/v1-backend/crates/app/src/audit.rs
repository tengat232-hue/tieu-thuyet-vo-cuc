//! Small helper for writing audit log entries.

use std::sync::Arc;
use ttvc_domain::{AppError, UserId};
use ttvc_ports::DbAdapter;

/// Write an audit log entry. Best-effort: failures are logged, not fatal.
pub async fn audit(
    db: &Arc<dyn DbAdapter>,
    actor_id: UserId,
    action: &str,
    metadata: serde_json::Value,
) -> Result<(), AppError> {
    db.insert_audit_log(actor_id, action, metadata).await
}
