//! The numbers of the control room, and the stories with unusual traffic.

use std::collections::HashMap;

use axum::http::Uri;
use kernel::{AppError, StoryId, Timestamp, vietnam_day};
use platform::AppState;
use stats::api::UnusualTest;
use time::macros::{format_description, offset};
use time::{Date, Duration};
use tokio::sync::Mutex;

use crate::api::dto::{KpisDto, UnusualItemDto, UnusualListDto, UnusualTestDto};
use crate::parts::query::{MAX_LIMIT, bad_filter, limit, param};

/// An answer is good for less than this.
const KEPT: Duration = Duration::seconds(5);

/// One answer for all viewers. Who asks while it is computed waits for it.
#[derive(Default)]
pub struct KeptKpis(Mutex<Option<KpisDto>>);

impl KeptKpis {
    pub async fn current(&self, state: &AppState) -> KpisDto {
        let mut kept = self.0.lock().await;
        let now = state.clock.now();
        if let Some(numbers) = *kept {
            let age = now.as_offset() - numbers.at.as_offset();
            if !age.is_negative() && age <= KEPT {
                return numbers;
            }
        }
        let numbers = compute(state, now).await;
        *kept = Some(numbers);
        numbers
    }
}

/// The number, or `None` and a line in the log when its source failed.
fn shown<T>(number: &'static str, result: Result<T, AppError>) -> Option<T> {
    result
        .map_err(|error| {
            let cause = format!("{:#}", anyhow::Error::from(error));
            tracing::error!(number, %cause, "a number of the control room is missing");
        })
        .ok()
}

/// Every source has its own connection, so a broken one disturbs no other.
async fn compute(state: &AppState, now: Timestamp) -> KpisDto {
    let today = vietnam_day(now);
    let reads = async {
        let mut conn = state.db.acquire().await?;
        stats::api::reads_on_day(&mut conn, today).await
    };
    let chapters = async {
        let midnight = Timestamp::from_offset(today.midnight().assume_offset(offset!(+7)));
        let mut conn = state.db.acquire().await?;
        let stories = catalog::api::published_since(&mut conn, midnight).await?;
        let count: u32 = stories.iter().map(|(_, count)| count).sum();
        Ok::<u32, AppError>(count)
    };
    let cases = async {
        let mut conn = state.db.acquire().await?;
        moderation::api::open_case_count(&mut conn).await
    };
    let (reads, chapters, cases) = tokio::join!(reads, chapters, cases);
    let cases = shown("cases", cases);
    let reads = if cases.is_none() { Ok(0) } else { reads };
    KpisDto {
        at: now,
        readers_online: Some(stats::api::readers_online()),
        reads_today: shown("reads_today", reads),
        new_chapters_today: shown("new_chapters_today", chapters),
        open_cases: cases.map(|count| count.open),
        overdue_cases: cases.map(|count| count.overdue),
    }
}

pub async fn unusual(
    state: &AppState,
    now: Timestamp,
    uri: &Uri,
) -> Result<UnusualListDto, AppError> {
    let day = match param(uri, "day") {
        None => vietnam_day(now),
        Some(text) => Date::parse(&text, format_description!("[year]-[month]-[day]"))
            .map_err(|_| bad_filter("day", "invalid"))?,
    };
    let limit = usize::try_from(limit(uri, MAX_LIMIT)?).unwrap_or(0);
    let mut conn = state.db.acquire().await?;
    let mut rows = stats::api::unusual(&mut conn, day).await?;
    rows.truncate(limit);
    let ids: Vec<StoryId> = rows.iter().map(|row| row.story).collect();
    let stories = catalog::api::story_refs(&mut conn, &ids).await?;
    let mut titles: HashMap<StoryId, String> = stories
        .into_iter()
        .map(|story| (story.id, story.title))
        .collect();
    let items = rows
        .into_iter()
        .filter_map(|row| {
            Some(UnusualItemDto {
                story_id: row.story.as_uuid(),
                title: titles.remove(&row.story)?,
                day: row.day.to_string(),
                test: match row.test {
                    UnusualTest::Burst => UnusualTestDto::Burst,
                    UnusualTest::Diversity => UnusualTestDto::Diversity,
                    UnusualTest::Jump => UnusualTestDto::Jump,
                },
                reads: row.reads,
                ratio: row.ratio,
            })
        })
        .collect();
    Ok(UnusualListDto { items })
}
