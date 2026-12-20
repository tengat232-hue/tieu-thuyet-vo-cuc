//! AI pre-screen helper. Advisory only — never auto-approves or auto-bans.

use std::sync::Arc;
use ttvc_domain::{AppError, Story};
use ttvc_ports::{AiProvider, ModerationVerdict};

/// Run the AI pre-screen over a story's title + synopsis.
/// Returns the verdict for logging; failures degrade to "pending human review".
pub async fn prescreen_story(
    ai: &Arc<dyn AiProvider>,
    story: &Story,
) -> Result<ModerationVerdict, AppError> {
    let text = format!("{}\n{}", story.title, story.synopsis);
    // Never fail submission because the AI is down — humans decide.
    match ai.moderate_text(&text).await {
        Ok(v) => Ok(v),
        Err(e) => {
            tracing::warn!(
                event = "ai.moderate.failed",
                story_id = %story.id,
                error = %e,
                "AI pre-screen failed; defaulting to human review"
            );
            Ok(ModerationVerdict {
                risk_score: 0.5,
                labels: vec!["unreviewed".to_string()],
                recommendation: "pending human review".to_string(),
            })
        }
    }
}
