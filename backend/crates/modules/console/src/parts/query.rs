//! The query of a request, with the refusals of the spec.

use std::collections::BTreeMap;

use axum::extract::Query;
use axum::http::Uri;
use kernel::AppError;

/// No list of the control room is longer.
pub const MAX_LIMIT: u32 = 50;

pub fn bad_filter(name: &str, reason: &'static str) -> AppError {
    let fields = BTreeMap::from([(name.to_owned(), reason)]);
    AppError::invalid("console.bad_filter", fields)
}

/// The first value of this name.
pub fn param(uri: &Uri, name: &str) -> Option<String> {
    let Query(pairs) = Query::<Vec<(String, String)>>::try_from_uri(uri).ok()?;
    let mut values = pairs.into_iter().filter(|(key, _)| key == name);
    values.next().map(|(_, value)| value)
}

pub fn limit(uri: &Uri, default: u32) -> Result<u32, AppError> {
    let Some(text) = param(uri, "limit") else {
        return Ok(default);
    };
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad_filter("limit", "invalid"));
    }
    match text.parse() {
        Ok(0) => Err(bad_filter("limit", "too_small")),
        Ok(limit) if limit <= MAX_LIMIT => Ok(limit),
        _ => Err(bad_filter("limit", "too_large")),
    }
}
