//! `sanctions` part: suspending and banning (ID-03). The routes are those of MO-01.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::time::Duration;

use axum::Router;
use kernel::{Actor, AppError, Capability, Ctx, Timestamp, UserId};
use platform::jobs::{JobContext, JobError, JobHandlerDef, NewJob, enqueue};
use platform::{AppState, ModuleDef};
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::api::{SanctionKind, db_err, forget_user};

const END: &str = "identity.end_suspension";

fn invalid(field: &str, why: &'static str) -> AppError {
    let fields = BTreeMap::from([(field.to_owned(), why)]);
    AppError::invalid("auth.sanction_invalid", fields)
}

#[derive(sqlx::FromRow)]
struct Target {
    status: String,
    is_owner: bool,
    staff: bool,
    admin: bool,
}

/// The account, locked until the caller commits. The owner, oneself, and whoever has more
/// rights are refused.
async fn target(conn: &mut PgConnection, ctx: &Ctx, user: UserId) -> Result<Target, AppError> {
    let target: Target = sqlx::query_as(
        "select case when deleted_at is null then status else 'deleted' end as status, is_owner,
             exists (select from identity.user_roles r where r.user_id = u.id
                 and r.role_id = (select id from identity.roles where key = 'staff')) as staff,
             exists (select from identity.user_roles r where r.user_id = u.id
                 and r.role_id = (select id from identity.roles where key = 'admin')) as admin
         from identity.users u where id = $1 for update",
    )
    .bind(user.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(db_err)?
    .ok_or_else(|| AppError::not_found("auth.user_not_found"))?;
    if target.is_owner {
        return Err(AppError::forbidden("auth.owner_protected"));
    }
    let (admin, owner) = match &ctx.actor {
        Actor::Guest { .. } => (false, false),
        Actor::User {
            roles, is_owner, ..
        } => (roles.iter().any(|r| r.0 == "admin"), *is_owner),
    };
    let above = (target.admin && !owner) || (target.staff && !admin);
    if above || ctx.actor.user_id() == Some(user) {
        return Err(AppError::forbidden("auth.forbidden"));
    }
    Ok(target)
}

pub(crate) async fn apply(
    conn: &mut PgConnection,
    ctx: &Ctx,
    user: UserId,
    kind: SanctionKind,
    until: Option<Timestamp>,
) -> Result<(), AppError> {
    let (capability, status) = match kind {
        SanctionKind::Suspend => (Capability::UserSuspend, "suspended"),
        SanctionKind::Ban => (Capability::UserBan, "banned"),
    };
    ctx.actor.require(capability)?;
    let target = target(conn, ctx, user).await?;
    if !["active", "suspended"].contains(&target.status.as_str()) {
        return Err(invalid("status", "not possible in this state"));
    }
    match (kind, until) {
        (SanctionKind::Suspend, Some(until)) if until <= ctx.now => {
            return Err(invalid("until", "not in the future"));
        }
        (SanctionKind::Ban, Some(_)) => return Err(invalid("until", "a ban has no end")),
        _ => {}
    }
    sqlx::query("update identity.users set status = $2, suspended_until = $3 where id = $1")
        .bind(user.as_uuid())
        .bind(status)
        .bind(until.map(|t| t.as_offset()))
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    sqlx::query("delete from identity.sessions where user_id = $1")
        .bind(user.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    sqlx::raw_sql("commit; begin")
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    if until.is_some() {
        let job = NewJob {
            kind: END,
            payload: json!({ "userId": user }),
            run_at: until,
            ..NewJob::default()
        };
        enqueue(conn, job).await.map_err(AppError::internal)?;
    }
    Ok(())
}

pub(crate) async fn lift(conn: &mut PgConnection, ctx: &Ctx, user: UserId) -> Result<(), AppError> {
    ctx.actor.require(Capability::UserSuspend)?;
    let target = target(conn, ctx, user).await?;
    if target.status == "banned" {
        ctx.actor.require(Capability::UserBan)?;
    }
    if !["suspended", "banned"].contains(&target.status.as_str()) {
        return Err(invalid("status", "there is no sanction"));
    }
    sqlx::query(
        "update identity.users set status = 'active', suspended_until = null where id = $1",
    )
    .bind(user.as_uuid())
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// The job at the end of a suspension. It asks the account whether it has ended, so it may
/// come late, twice, or for a suspension that was replaced.
fn end(
    ctx: JobContext,
    payload: Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move {
        let user: UserId = serde_json::from_value(payload["userId"].clone())
            .map_err(|e| JobError::Permanent(e.into()))?;
        let mut conn = ctx.db.acquire().await?;
        sqlx::query(
            "update identity.users set status = 'active', suspended_until = null
             where id = $1 and status = 'suspended' and suspended_until <= $2
                 and deleted_at is null",
        )
        .bind(user.as_uuid())
        .bind(ctx.clock.now().as_offset())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        forget_user(user);
        Ok(())
    })
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    utoipa::openapi::OpenApi::default()
}

/// The jobs of this part.
const JOBS: &[JobHandlerDef] = &[JobHandlerDef {
    kind: END,
    handler: end,
    timeout: Duration::from_secs(30),
}];

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::routing::get;
    use platform::testing::TestDb;
    use platform::{Config, Ports, Registry};
    use std::collections::HashMap;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// This part declares no route yet: it must keep the routes already
    /// registered and declare none in `OpenAPI`. A later module replaces
    /// only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = TestDb::new().await;
        let settings = HashMap::from([
            (
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app@127.0.0.1:1/vocuc".to_owned(),
            ),
            (
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            ),
            ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
            ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
        ]);
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(Config::from_map(&settings).expect("valid test config")),
            clock: Arc::new(kernel::SystemClock),
            registry: Arc::new(Registry::build(&[def()]).expect("the part fits")),
        };
        let app = routes(Router::new().route("/probe", get(|| async { StatusCode::OK })))
            .with_state(state);
        let request = Request::builder()
            .uri("/probe")
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::OK);
        let document = serde_json::to_value(openapi()).unwrap();
        assert!(
            document["paths"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        );
    }
}
