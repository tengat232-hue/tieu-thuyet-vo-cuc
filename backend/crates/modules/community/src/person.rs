//! The one lock of a person in this crate (CM-01, CM-02).

use kernel::{AppError, UserId};
use sqlx::PgConnection;

use crate::api::db_err;

/// Whoever writes something of a person takes this first, until the end of
/// the transaction.
pub(crate) async fn lock_person(conn: &mut PgConnection, user: UserId) -> Result<(), AppError> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended('community.person:' || $1::text, 0))",
    )
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}
