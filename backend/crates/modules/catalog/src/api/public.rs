//! Shared helpers of the public catalog routes (CT-01).

use std::collections::{BTreeMap, HashMap};

use kernel::{AppError, MediaId, UserId};
use serde::de::DeserializeOwned;
use sqlx::PgConnection;
use uuid::Uuid;

use super::dto::{AuthorDto, CoverDto};

pub fn query_params(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw else { return Vec::new() };
    url::form_urlencoded::parse(raw.as_bytes())
        .into_owned()
        .collect()
}

pub fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// `limit` with the refusal words of the spec; `None` when it is wrong.
pub fn limit_value(
    params: &[(String, String)],
    default: u32,
    max: u32,
    fields: &mut BTreeMap<String, &'static str>,
) -> Option<u32> {
    let Some(raw) = param(params, "limit") else {
        return Some(default);
    };
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        fields.insert("limit".to_owned(), "invalid");
        return None;
    }
    let trimmed = raw.trim_start_matches('0');
    if trimmed.len() > 10 {
        fields.insert("limit".to_owned(), "too_large");
        return None;
    }
    let value: u64 = trimmed.parse().unwrap_or(0);
    if value == 0 {
        fields.insert("limit".to_owned(), "too_small");
        None
    } else if value > u64::from(max) {
        fields.insert("limit".to_owned(), "too_large");
        None
    } else {
        Some(u32::try_from(value).unwrap_or(max))
    }
}

pub fn bad_filter(fields: BTreeMap<String, &'static str>) -> AppError {
    AppError::invalid("catalog.bad_filter", fields)
}

pub fn bad_cursor() -> AppError {
    AppError::invalid("pagination.bad_cursor", BTreeMap::new())
}

pub fn cursor_encode<T: serde::Serialize>(value: &T) -> String {
    use base64::Engine as _;
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn cursor_decode<T: DeserializeOwned>(raw: &str) -> Option<T> {
    use base64::Engine as _;
    if raw.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// A short hash of the filters a cursor was made with. It only has to
/// match between the request that made the cursor and the next one.
pub fn filter_hash(parts: &[Option<&str>]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// Covers for these media ids; a missing size means no cover is shown.
pub async fn covers(
    conn: &mut PgConnection,
    ids: &[Option<Uuid>],
) -> Result<Vec<Option<CoverDto>>, AppError> {
    let wanted: Vec<MediaId> = ids
        .iter()
        .flatten()
        .map(|id| MediaId::from_uuid(*id))
        .collect();
    let found = media::api::variants(conn, &wanted).await?;
    let by_id: HashMap<Uuid, CoverDto> = found
        .into_iter()
        .filter_map(|v| {
            Some((
                v.id.as_uuid(),
                CoverDto {
                    s: v.s?,
                    m: v.m?,
                    l: v.l?,
                    color: v.dominant_color?,
                },
            ))
        })
        .collect();
    Ok(ids
        .iter()
        .map(|id| id.and_then(|id| by_id.get(&id).cloned()))
        .collect())
}

/// Author DTOs with handles where the author has an account.
pub async fn authors(
    conn: &mut PgConnection,
    rows: &[(Uuid, String)],
) -> Result<Vec<AuthorDto>, AppError> {
    let ids: Vec<UserId> = rows.iter().map(|(id, _)| UserId::from_uuid(*id)).collect();
    let public = identity::api::users_public(conn, &ids).await?;
    let handles: HashMap<Uuid, String> = public
        .into_iter()
        .map(|user| (user.id.as_uuid(), user.handle))
        .collect();
    Ok(rows
        .iter()
        .map(|(id, pen_name)| AuthorDto {
            user_id: *id,
            pen_name: pen_name.clone(),
            handle: handles.get(id).cloned(),
        })
        .collect())
}
