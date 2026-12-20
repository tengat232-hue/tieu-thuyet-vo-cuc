//! AI provider stub.
//!
//! Logs the moderation request (length only — never content) and returns an
//! advisory "pending human review" verdict. A human moderator always makes
//! the final call.
//!
//! TODO: wire a real OpenAI-compatible provider here using `AI_PROVIDER`,
//! `AI_BASE_URL`, `AI_API_KEY` (omniroute / 9router / deepseek / hermes).

use async_trait::async_trait;
use ttvc_domain::AppError;
use ttvc_ports::{AiProvider, ModerationVerdict};

pub struct StubAiProvider {
    provider_name: String,
}

impl StubAiProvider {
    pub fn new(provider_name: String) -> Self {
        Self { provider_name }
    }
}

#[async_trait]
impl AiProvider for StubAiProvider {
    async fn moderate_text(&self, text: &str) -> Result<ModerationVerdict, AppError> {
        // Log metadata only — never the user content (PII).
        tracing::info!(
            event = "ai.moderate",
            provider = %self.provider_name,
            text_len = text.len(),
            "AI pre-screen requested (stub)"
        );
        // TODO: POST {AI_BASE_URL}/chat/completions with a moderation prompt,
        // parse risk_score from the response, retry + fallback chain.
        Ok(ModerationVerdict {
            risk_score: 0.5,
            labels: vec!["unreviewed".to_string()],
            recommendation: "pending human review".to_string(),
        })
    }

    fn provider_name(&self) -> &str {
        &self.provider_name
    }
}
