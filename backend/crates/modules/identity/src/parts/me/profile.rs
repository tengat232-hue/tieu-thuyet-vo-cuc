//! Throwaway reference for the acceptance pack of ID-02 (never merged): the smallest code
//! that does what the pack asks for.
#![allow(clippy::pedantic)]

use kernel::text::clean_text;
use kernel::{Actor, AppError, UserId};
use platform::AppState;
use platform::access::SessionActor;
use unicode_normalization::UnicodeNormalization;

use crate::api::db_err;
use crate::api::dto::{MeDto, PatchMeRequest};
use crate::parts::register::accounts::wrong_field;

type Row = (String, String, String, bool);

fn shown(actor: &SessionActor, (handle, display_name, bio, mfa_enabled): Row) -> MeDto {
    let (roles, capabilities, verified) = match &actor.ctx.actor {
        Actor::User {
            roles,
            capabilities,
            verified,
            ..
        } => (
            roles.iter().map(|role| role.0.clone()).collect(),
            kernel::Capability::ALL
                .iter()
                .filter(|c| capabilities.contains(**c))
                .map(|c| c.as_str().to_owned())
                .collect(),
            *verified,
        ),
        Actor::Guest { .. } => (Vec::new(), Vec::new(), false),
    };
    MeDto {
        id: actor.id.as_uuid(),
        handle,
        display_name,
        bio,
        verified,
        roles,
        capabilities,
        mfa_enabled,
    }
}

fn wrong(code: &'static str, field: &str) -> AppError {
    wrong_field(code, 422, field, "invalid")
}

/// Reads, or changes and reads: one statement in both cases.
async fn row(
    state: &AppState,
    user: UserId,
    sql: &'static str,
    values: Option<(Option<String>, Option<String>)>,
) -> Result<Row, AppError> {
    let mut conn = state.db.acquire().await?;
    let mut query = sqlx::query_as(sql).bind(user.as_uuid());
    if let Some((name, bio)) = values {
        query = query.bind(name).bind(bio);
    }
    query.fetch_one(&mut *conn).await.map_err(db_err)
}

pub(super) async fn read(state: &AppState, actor: &SessionActor) -> Result<MeDto, AppError> {
    let sql = "select handle::text, display_name, bio, totp_enabled_at is not null
               from identity.users where id = $1";
    Ok(shown(actor, row(state, actor.id, sql, None).await?))
}

pub(super) async fn change(
    state: &AppState,
    actor: &SessionActor,
    body: PatchMeRequest,
) -> Result<MeDto, AppError> {
    let name = body
        .display_name
        .map(|name| {
            let name = name.trim().nfc().collect::<String>();
            let fits = (1..=40).contains(&name.chars().count());
            fits.then_some(name).ok_or(())
        })
        .transpose()
        .map_err(|()| wrong("auth.display_name_invalid", "displayName"))?;
    let bio = body
        .bio
        .map(|bio| clean_text(&bio, 0..=500))
        .transpose()
        .map_err(|_| wrong("auth.bio_invalid", "bio"))?;
    let sql = "update identity.users set display_name = coalesce($2, display_name),
                   bio = coalesce($3, bio) where id = $1
               returning handle::text, display_name, bio, totp_enabled_at is not null";
    let row = row(state, actor.id, sql, Some((name, bio))).await?;
    Ok(shown(actor, row))
}
