//! Shared helpers of the public catalog routes (CT-01).

use std::collections::{BTreeMap, HashMap};

use kernel::{AppError, MediaId, UserId};
use serde::de::DeserializeOwned;
use sqlx::PgConnection;
use uuid::Uuid;

use super::dto::{AuthorDto, CoverDto};

pub fn query_params(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw else { return Vec::new() };
    raw.split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            (decode(name), decode(value))
        })
        .collect()
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = |b: u8| match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                };
                if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    out.push(hi * 16 + lo);
                    i += 2;
                } else {
                    out.push(bytes[i]);
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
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

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn cursor_encode<T: serde::Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let shift = u32::try_from(3 - chunk.len()).unwrap_or(0) * 8;
        let n = chunk
            .iter()
            .fold(0_u32, |acc, b| (acc << 8) | u32::from(*b))
            << shift;
        for i in 0..=chunk.len() {
            let at =
                usize::try_from((n >> (18 - 6 * u32::try_from(i).unwrap_or(0))) & 63).unwrap_or(0);
            out.push(B64[at] as char);
        }
    }
    out
}

pub fn cursor_decode<T: DeserializeOwned>(raw: &str) -> Option<T> {
    if raw.is_empty() || raw.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::new();
    let mut acc = 0_u32;
    let mut bits = 0_u32;
    for c in raw.bytes() {
        let value = u32::try_from(B64.iter().position(|b| *b == c)?).ok()?;
        acc = (acc << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((acc >> bits) & 0xff).unwrap_or(0));
        }
    }
    if bits >= 6 || (acc & ((1 << bits) - 1)) != 0 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// A short stable hash of the filters a cursor was made with.
pub fn filter_hash(parts: &[Option<&str>]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for part in parts {
        for byte in part.unwrap_or("").bytes().chain([0xff]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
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
