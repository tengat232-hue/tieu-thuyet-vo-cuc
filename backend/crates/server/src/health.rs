//! Health and readiness handlers (M0-06 verify stub).

use std::collections::HashSet;

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::RequestId;
use platform::AppState;
use serde_json::json;

use crate::error::envelope_response;

pub async fn migrations_pending(db: &platform::Db) -> Result<bool, anyhow::Error> {
    let migrator = sqlx::migrate!("../../migrations");
    let applied: Vec<i64> =
        sqlx::query_scalar("select version from _sqlx_migrations where success = true")
            .fetch_all(db.pool())
            .await
            .unwrap_or_default();
    let applied_set: HashSet<i64> = applied.into_iter().collect();
    Ok(migrator.iter().any(|m| !applied_set.contains(&m.version)))
}

pub async fn health() -> impl IntoResponse {
    (StatusCode::OK, Json(json!({ "status": "ok" })))
}

pub async fn ready(
    State(state): State<AppState>,
    Extension(req_id): Extension<RequestId>,
) -> Response {
    if state.db.ping().await.is_err() {
        return envelope_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "server.not_ready",
            "database unavailable",
            &req_id.0,
            None,
        );
    }
    match migrations_pending(&state.db).await {
        Ok(false) => (StatusCode::OK, Json(json!({ "status": "ok" }))).into_response(),
        Ok(true) | Err(_) => envelope_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "server.not_ready",
            "pending migrations",
            &req_id.0,
            None,
        ),
    }
}
