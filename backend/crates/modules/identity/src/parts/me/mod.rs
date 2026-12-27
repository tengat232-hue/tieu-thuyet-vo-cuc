//! `me` part: my account, read and change (ID-02; Release 0.9 step 3).

use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::extract::{Extension, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use kernel::text::{clean_line, clean_text};
use kernel::{AppError, RequestId};
use platform::access::Session;
use platform::http::error_response;
use platform::{AppState, ModuleDef};

use crate::api::accounts;
use crate::api::db_err;
use crate::api::dto::{MeDto, PatchMeRequest};

#[utoipa::path(
    get,
    path = "/api/v1/me",
    responses((status = 200, description = "My account", body = MeDto))
)]
pub async fn get_me(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
) -> Response {
    let found = async {
        let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
        accounts::me_dto(&mut conn, person.id.as_uuid()).await
    };
    match found.await {
        Ok(Some(me)) => Json(me).into_response(),
        Ok(None) => error_response(&AppError::not_found("auth.user_not_found"), &request_id),
        Err(err) => error_response(&err, &request_id),
    }
}

#[utoipa::path(
    patch,
    path = "/api/v1/me",
    request_body = PatchMeRequest,
    responses((status = 200, description = "My account, changed", body = MeDto))
)]
pub async fn patch_me(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Session(person): Session,
    Json(body): Json<PatchMeRequest>,
) -> Response {
    match patch_inner(&state, person.id.as_uuid(), body).await {
        Ok(me) => Json(me).into_response(),
        Err(err) => error_response(&err, &request_id),
    }
}

async fn patch_inner(
    state: &AppState,
    user: uuid::Uuid,
    body: PatchMeRequest,
) -> Result<MeDto, AppError> {
    // Display name 1-40, bio at most 500, cleaned by CN-01 (ID-02). Stored as
    // plain text; the frontend escapes it when rendering.
    let display_name = match body.display_name {
        Some(name) => Some(clean_line(&name, 1..=40).map_err(|_| {
            let mut fields = BTreeMap::new();
            fields.insert(
                "displayName".to_owned(),
                "Tên hiển thị cần 1-40 ký tự, không chứa ký tự ẩn.",
            );
            AppError::invalid("auth.display_name_invalid", fields)
        })?),
        None => None,
    };
    let bio = match body.bio {
        Some(text) => Some(clean_text(&text, 0..=500).map_err(|_| {
            let mut fields = BTreeMap::new();
            fields.insert("bio".to_owned(), "Giới thiệu tối đa 500 ký tự.");
            AppError::invalid("auth.bio_invalid", fields)
        })?),
        None => None,
    };
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    sqlx::query(
        "update identity.users \
         set display_name = coalesce($2, display_name), \
             bio = coalesce($3, bio), updated_at = now() \
         where id = $1",
    )
    .bind(user)
    .bind(display_name)
    .bind(bio)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    accounts::me_dto(&mut conn, user)
        .await?
        .ok_or_else(|| AppError::not_found("auth.user_not_found"))
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(get_me, patch_me), components(schemas(MeDto, PatchMeRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/me", get(get_me).patch(patch_me))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "identity",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: &[],
    }
}
