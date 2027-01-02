//! `AppError`: stable machine code (`<module>.<reason>`), HTTP status,
//! optional per-field messages. `Display` never includes the source error,
//! so internal details cannot leak into logs or responses by accident.
//! `Error::source` gives it to code that reports the cause on purpose.

use std::collections::BTreeMap;
use std::fmt;

pub type ErrorCode = &'static str;

pub struct AppError {
    pub code: ErrorCode,
    pub status: u16,
    pub fields: Option<BTreeMap<String, &'static str>>,
    pub source: Option<anyhow::Error>,
    /// Data for the reader, sent as `error.details` (PL-02). Only the codes that API
    /// section 1 names have it. It is never logged: `Debug` hides it as well.
    pub details: Option<serde_json::Value>,
}

impl AppError {
    fn new(code: ErrorCode, status: u16) -> Self {
        Self {
            code,
            status,
            fields: None,
            source: None,
            details: None,
        }
    }

    #[must_use]
    pub fn with_details(self, details: serde_json::Value) -> Self {
        Self {
            details: Some(details),
            ..self
        }
    }

    #[must_use]
    pub fn not_found(code: ErrorCode) -> Self {
        Self::new(code, 404)
    }

    #[must_use]
    pub fn invalid(code: ErrorCode, fields: BTreeMap<String, &'static str>) -> Self {
        Self {
            fields: Some(fields),
            ..Self::new(code, 422)
        }
    }

    #[must_use]
    pub fn forbidden(code: ErrorCode) -> Self {
        Self::new(code, 403)
    }

    #[must_use]
    pub fn conflict(code: ErrorCode) -> Self {
        Self::new(code, 409)
    }

    #[must_use]
    pub fn internal(source: anyhow::Error) -> Self {
        Self {
            source: Some(source),
            ..Self::new("internal.error", 500)
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.code, self.status)
    }
}

impl fmt::Debug for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppError")
            .field("code", &self.code)
            .field("status", &self.status)
            .field("fields", &self.fields)
            .field("source", &self.source)
            .field("details", &self.details.as_ref().map(|_| "hidden"))
            .finish()
    }
}

impl std::error::Error for AppError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|cause| {
            let cause: &(dyn std::error::Error + 'static) = cause.as_ref();
            cause
        })
    }
}
