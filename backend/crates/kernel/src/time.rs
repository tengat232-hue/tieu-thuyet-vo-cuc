//! `Timestamp`: always UTC, serialized as ISO 8601 with `Z`.
//! Non-UTC input is converted to UTC on deserialize.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Timestamp(OffsetDateTime);

impl Timestamp {
    #[must_use]
    pub fn now() -> Self {
        Self(OffsetDateTime::now_utc())
    }

    #[must_use]
    pub const fn from_offset(dt: OffsetDateTime) -> Self {
        Self(dt.to_offset(time::UtcOffset::UTC))
    }

    #[must_use]
    pub const fn as_offset(&self) -> OffsetDateTime {
        self.0
    }

    #[must_use]
    pub fn add(&self, d: std::time::Duration) -> Self {
        Self(self.0 + d)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let s = self.0.format(&Rfc3339).map_err(serde::ser::Error::custom)?;
        // Rfc3339 renders UTC as +00:00; the contract is the Z suffix.
        serializer.serialize_str(&s.replace("+00:00", "Z"))
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        let dt = OffsetDateTime::parse(&s, &Rfc3339).map_err(serde::de::Error::custom)?;
        Ok(Self::from_offset(dt))
    }
}

/// The Vietnam day (UTC+7, no summer time) of a moment: it changes at
/// 17:00 UTC. One function for everybody (CN-03).
#[must_use]
pub fn vietnam_day(at: Timestamp) -> time::Date {
    (at.as_offset() + std::time::Duration::from_hours(7)).date()
}
