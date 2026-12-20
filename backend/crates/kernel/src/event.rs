//! Domain event trait (INTEGRATION section 6). Emitting is M0-29.

use serde::Serialize;
use serde::de::DeserializeOwned;

pub trait Event: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Like `catalog.chapter_published.v1`.
    const KIND: &'static str;
}

/// `^[a-z_]+\.[a-z_]+\.v[0-9]+$`
#[must_use]
pub fn is_valid_event_kind(s: &str) -> bool {
    let mut parts = s.split('.');
    let (Some(module), Some(name), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    word(module)
        && word(name)
        && version.len() > 1
        && version.starts_with('v')
        && version[1..].chars().all(|c| c.is_ascii_digit())
}
