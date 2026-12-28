//! Security events, notices by mail and alerts to the owner.

use std::pin::Pin;

use kernel::{AppError, RequestId, Timestamp, UserId};
use platform::jobs::{JobContext, JobError, NewJob, enqueue};
use platform::ports::Alert;
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::api::db_err;

pub(crate) const ALERT: &str = "identity.security_alert";
const MAIL: &str = "identity.email_send";

/// Is this account staff or admin? It has more rules than others.
pub(crate) async fn is_staff(conn: &mut PgConnection, user: UserId) -> Result<bool, AppError> {
    sqlx::query_scalar(
        "select exists (select from identity.user_roles u
             join identity.roles r on r.id = u.role_id
             where u.user_id = $1 and r.key in ('staff', 'admin'))",
    )
    .bind(user.as_uuid())
    .fetch_one(conn)
    .await
    .map_err(db_err)
}

/// One row, and for staff and admins one alert without a name in it.
pub(crate) async fn report(
    conn: &mut PgConnection,
    user: UserId,
    kind: &'static str,
    at: Timestamp,
    request_id: &RequestId,
) -> Result<(), AppError> {
    sqlx::query(
        "insert into identity.security_events (at, user_id, kind, request_id)
         values ($1, $2, $3, $4)",
    )
    .bind(at.as_offset())
    .bind(user.as_uuid())
    .bind(kind)
    .bind(&request_id.0)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    if is_staff(conn, user).await? {
        let payload = json!({ "kind": kind, "at": at, "requestId": request_id.0 });
        send(conn, ALERT, payload).await?;
    }
    Ok(())
}

/// A notice for the owner of the account. The handler is part of ID-02.
pub(crate) async fn notice(
    conn: &mut PgConnection,
    user: UserId,
    purpose: &'static str,
) -> Result<(), AppError> {
    let mut payload = json!({ "userId": user, "purpose": purpose });
    if purpose == "verify_email" {
        payload["token"] = json!(crate::id01::encode(&crate::id01::random()));
    }
    send(conn, MAIL, payload).await
}

async fn send(conn: &mut PgConnection, kind: &'static str, payload: Value) -> Result<(), AppError> {
    let job = NewJob {
        kind,
        payload,
        ..NewJob::default()
    };
    enqueue(conn, job).await.map_err(AppError::internal)?;
    Ok(())
}

/// The job: one text for the owner of the site.
pub(crate) fn alert(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let part = |name: &str| payload[name].as_str().unwrap_or("?").to_owned();
        let text = format!(
            "Bảo mật: {}, {}, {}",
            part("kind"),
            part("at"),
            part("requestId")
        );
        let sent = ctx.ports.alerter.alert(Alert { text }).await;
        sent.map_err(|e| JobError::Retry(e.into()))
    })
}
