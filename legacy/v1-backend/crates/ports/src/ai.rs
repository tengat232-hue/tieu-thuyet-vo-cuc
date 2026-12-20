//! AI provider port (OpenAI-compatible).
//!
//! Switching providers (omniroute / 9router / deepseek / hermes) is a config
//! change (`AI_PROVIDER`, `AI_BASE_URL`, `AI_API_KEY`) — never a code change.

use async_trait::async_trait;
use ttvc_domain::AppError;

/// Verdict of an AI pre-screen. Advisory only: the system never auto-bans
/// based on AI output — a human always reviews.
#[derive(Debug, Clone)]
pub struct ModerationVerdict {
    /// 0.0 (clean) .. 1.0 (certain violation)
    pub risk_score: f32,
    pub labels: Vec<String>,
    /// Human-readable recommendation, e.g. "pending human review".
    pub recommendation: String,
}

#[async_trait]
pub trait AiProvider: Send + Sync {
    /// Pre-screen text for toxicity / NSFW / PII. Returns an advisory verdict.
    async fn moderate_text(&self, text: &str) -> Result<ModerationVerdict, AppError>;

    /// Provider name for logs and `/ai/providers`.
    fn provider_name(&self) -> &str;
}
