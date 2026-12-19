//! Value objects: parse-once validated inputs ("parse, don't validate").
//!
//! API DTOs are converted into these types at the boundary. The `app` layer
//! only ever receives already-valid values.

use crate::error::AppError;

/// Validate an email address (format check only — deliverability is out of scope).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email(String);

impl Email {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let v = raw.trim().to_lowercase();
        if v.len() < 5 || v.len() > 254 || !v.contains('@') {
            return Err(AppError::BadRequest("email không hợp lệ".into()));
        }
        let parts: Vec<&str> = v.split('@').collect();
        if parts.len() != 2 || parts[0].is_empty() || !parts[1].contains('.') {
            return Err(AppError::BadRequest("email không hợp lệ".into()));
        }
        Ok(Self(v))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Email {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A story title: 1–200 chars after trimming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryTitle(String);

impl StoryTitle {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let v = raw.trim();
        if v.is_empty() || v.chars().count() > 200 {
            return Err(AppError::BadRequest(
                "tiêu đề phải từ 1 đến 200 ký tự".into(),
            ));
        }
        Ok(Self(v.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// URL slug: lowercase alphanumerics and dashes only.
/// Manual char check (no regex) — ReDoS-safe by construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slug(String);

impl Slug {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let v = raw.trim().to_lowercase();
        if v.is_empty() || v.len() > 80 {
            return Err(AppError::BadRequest("slug phải từ 1 đến 80 ký tự".into()));
        }
        if !v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(AppError::BadRequest(
                "slug chỉ gồm chữ thường, số và dấu gạch ngang".into(),
            ));
        }
        Ok(Self(v))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Display name: 1–50 chars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayName(String);

impl DisplayName {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let v = raw.trim();
        if v.is_empty() || v.chars().count() > 50 {
            return Err(AppError::BadRequest(
                "tên hiển thị phải từ 1 đến 50 ký tự".into(),
            ));
        }
        Ok(Self(v.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Plain-text password candidate: minimum 8 chars. Never stored — hashed immediately.
#[derive(Debug, Clone)]
pub struct Password(String);

impl Password {
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        if raw.chars().count() < 8 {
            return Err(AppError::BadRequest(
                "mật khẩu phải có ít nhất 8 ký tự".into(),
            ));
        }
        if raw.chars().count() > 128 {
            return Err(AppError::BadRequest("mật khẩu quá dài".into()));
        }
        Ok(Self(raw.to_string()))
    }

    /// Expose the secret only to the hashing function. Never log this.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

/// Normalize a free-form tag name: trim + lowercase, 1–30 chars.
pub fn normalize_tag_name(raw: &str) -> Result<String, AppError> {
    let v = raw.trim().to_lowercase();
    if v.is_empty() || v.chars().count() > 30 {
        return Err(AppError::BadRequest(
            "nhãn phải từ 1 đến 30 ký tự".into(),
        ));
    }
    Ok(v)
}

/// Validate star rating 1–5.
pub fn parse_stars(stars: i16) -> Result<i16, AppError> {
    if !(1..=5).contains(&stars) {
        return Err(AppError::Unprocessable("đánh giá phải từ 1 đến 5 sao".into()));
    }
    Ok(stars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_rejects_bad_chars() {
        assert!(Slug::parse("Tu Tiên!").is_err());
        assert!(Slug::parse("tu-tien").is_ok());
    }

    #[test]
    fn tag_normalization() {
        assert_eq!(normalize_tag_name("  Hệ Thống ").unwrap(), "hệ thống");
        assert!(normalize_tag_name("").is_err());
    }
}
