//! Vietnamese-aware text helpers (ADR-013). Exact rules are the `rule`
//! fields of testdata/vectors/text.*.json.

use unicode_normalization::UnicodeNormalization;

/// NFC, đ/Đ to d/D, strip combining marks (NFD), lowercase,
/// trim and collapse whitespace to one space.
#[must_use]
pub fn normalize_vi(s: &str) -> String {
    let nfc: String = s.nfc().collect();
    let replaced: String = nfc
        .chars()
        .map(|c| match c {
            'đ' => 'd',
            'Đ' => 'D',
            other => other,
        })
        .collect();
    let stripped: String = replaced
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect();
    stripped
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `normalize_vi`, runs outside [a-z0-9] become one '-', trim '-',
/// truncate to 80 chars, trim trailing '-'.
#[must_use]
pub fn slugify(s: &str) -> String {
    let normalized = normalize_vi(s);
    let mut slug = String::new();
    let mut last_dash = true; // suppress leading dash
    for c in normalized.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    let mut slug: String = slug.chars().take(80).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// Counts Unicode scalar values after NFC, inclusive bounds.
#[must_use]
pub fn char_len_between(s: &str, min: usize, max: usize) -> bool {
    let n = s.nfc().count();
    n >= min && n <= max
}
