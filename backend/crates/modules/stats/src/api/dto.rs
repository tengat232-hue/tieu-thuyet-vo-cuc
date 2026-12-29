//! API types of stats (CN-03). An answer holds every field, and exactly
//! the fields that may be `null` are `Option` with `required = true`. A
//! request refuses a field it does not know.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The heartbeat of a reader on a chapter: it holds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PresenceRequest {}

/// The range of the Studio statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum StatsRange {
    #[serde(rename = "7d")]
    #[schema(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    #[schema(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    #[schema(rename = "90d")]
    Days90,
}

/// One day of the Studio series; `day` is a Vietnam day, `2027-01-15`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StatsDayDto {
    pub day: String,
    pub reads: u32,
    pub follows: u32,
    pub comments: u32,
    pub ratings: u32,
    pub complete: bool,
}

/// The four numbers of a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StatsNumbersDto {
    pub reads: u32,
    pub follows: u32,
    pub comments: u32,
    pub ratings: u32,
}

/// The change against the period before, as a ratio; `null` when there
/// is nothing to compare with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct StatsChangeDto {
    #[schema(required = true)]
    pub reads: Option<f64>,
    #[schema(required = true)]
    pub follows: Option<f64>,
    #[schema(required = true)]
    pub comments: Option<f64>,
    #[schema(required = true)]
    pub ratings: Option<f64>,
}

/// One chapter of the reader heat, `level` 0 to 4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChapterHeatDto {
    pub number: u32,
    pub title: String,
    pub reads: u32,
    pub rereads: u32,
    pub level: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct StudioStatsDto {
    pub series: Vec<StatsDayDto>,
    pub totals: StatsNumbersDto,
    pub change: StatsChangeDto,
    pub heat: Vec<ChapterHeatDto>,
}
