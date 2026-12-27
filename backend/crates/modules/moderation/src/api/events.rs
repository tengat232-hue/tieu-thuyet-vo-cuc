//! Event types of this crate.

use kernel::{CaseId, Event, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{DecisionAction, ReasonCode};
use crate::parts::cases::TargetType;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionMadeV1 {
    pub case_id: CaseId,
    pub target_type: TargetType,
    pub target_id: Uuid,
    pub action: DecisionAction,
    pub reason_code: Option<ReasonCode>,
    pub affected_user_id: Option<UserId>,
}

impl Event for DecisionMadeV1 {
    const KIND: &'static str = "moderation.decision_made.v1";
}
