//! API types of discovery (CN-03). An answer holds every field, and
//! exactly the fields that may be `null` are `Option` with
//! `required = true`. `Card` is written as everywhere
//! (`catalog::api::dto::ListedStoryDto`).

use catalog::api::dto::ListedStoryDto;
use kernel::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RankingKindDto {
    Hot,
    Weekly,
    Monthly,
    AllTime,
    New,
}

/// One place of a ranking; `movement` is `null` for a new entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct RankingItemDto {
    pub rank: u32,
    #[schema(required = true)]
    pub movement: Option<i32>,
    pub value: f64,
    pub story: ListedStoryDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RankingsDto {
    pub kind: RankingKindDto,
    #[schema(value_type = String, format = DateTime)]
    pub computed_at: Timestamp,
    /// The Vietnam day the movement is measured against, `2027-01-15`.
    #[schema(required = true)]
    pub compared_with: Option<String>,
    pub items: Vec<RankingItemDto>,
}

/// Where the query stands in the title, in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MarkDto {
    pub start: u32,
    pub length: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct SearchItemDto {
    pub story: ListedStoryDto,
    pub marks: Vec<MarkDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchDto {
    pub items: Vec<SearchItemDto>,
    #[schema(required = true)]
    pub did_you_mean: Option<String>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

/// One suggestion, at most 8 of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuggestItemDto {
    pub slug: String,
    pub title: String,
    pub pen_name: String,
    #[schema(required = true)]
    pub cover: Option<catalog::api::dto::CoverDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SuggestDto {
    pub items: Vec<SuggestItemDto>,
}
