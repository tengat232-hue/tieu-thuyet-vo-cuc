//! Cursor pagination (API section 1): opaque base64url(JSON) cursor,
//! limit clamped to 1..=50, default 20.

use crate::AppError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) + (u32::from(b[1]) << 8) + u32::from(b[2]);
        for i in 0..=chunk.len() {
            out.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(s.len());
    for c in s.bytes() {
        vals.push(u32::try_from(B64.iter().position(|&x| x == c)?).ok()?);
    }
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut n = 0_u32;
        for (i, v) in chunk.iter().enumerate() {
            n += v << (18 - 6 * i);
        }
        out.push(u8::try_from((n >> 16) & 0xff).expect("masked"));
        if chunk.len() > 2 {
            out.push(u8::try_from((n >> 8) & 0xff).expect("masked"));
        }
        if chunk.len() > 3 {
            out.push(u8::try_from(n & 0xff).expect("masked"));
        }
    }
    Some(out)
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cursor(String);

impl Cursor {
    pub fn encode<T: Serialize>(value: &T) -> Self {
        let json = serde_json::to_vec(value).expect("cursor value serializes");
        Self(b64_encode(&json))
    }

    pub fn decode<T: DeserializeOwned>(&self) -> Result<T, AppError> {
        let bad = || {
            AppError::invalid(
                "pagination.bad_cursor",
                std::collections::BTreeMap::default(),
            )
        };
        let bytes = b64_decode(&self.0).ok_or_else(bad)?;
        serde_json::from_slice(&bytes).map_err(|_| bad())
    }

    #[must_use]
    pub fn from_raw(raw: &str) -> Self {
        Self(raw.to_string())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug)]
pub struct PageRequest {
    pub cursor: Option<Cursor>,
    pub limit: u16,
}

impl PageRequest {
    #[must_use]
    pub fn new(limit: Option<u16>) -> Self {
        Self {
            cursor: None,
            limit: limit.unwrap_or(20).clamp(1, 50),
        }
    }
}

impl Default for PageRequest {
    fn default() -> Self {
        Self::new(None)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<Cursor>,
}
