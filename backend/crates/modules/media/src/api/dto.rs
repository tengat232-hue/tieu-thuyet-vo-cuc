//! API types of media (CN-01). The routes are declared, not built.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UploadResponse {
    pub id: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaVariantsDto {
    pub s: Option<String>,
    pub m: Option<String>,
    pub l: Option<String>,
    pub og: Option<String>,
    pub dominant_color: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaDto {
    pub id: Uuid,
    pub state: String,
    pub failure: Option<String>,
    pub variants: Option<MediaVariantsDto>,
}
