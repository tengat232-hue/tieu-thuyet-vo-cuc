//! What a line of the list shows, looked up when it is read.

use std::collections::HashMap;

use catalog::api::{ChapterRef, StoryRef};
use kernel::{AppError, ChapterId, CommentId, StoryId, Timestamp, UserId};
use moderation::api::events::DecisionTarget;
use moderation::api::{DecisionAction, ReasonCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::api::dto::{NoticeDto, NoticeKindDto};
use crate::parts::decisions::line;

#[derive(sqlx::FromRow)]
pub(super) struct Row {
    pub id: Uuid,
    pub kind: String,
    pub payload: serde_json::Value,
    pub created_at: OffsetDateTime,
    pub read: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chapters {
    story_id: StoryId,
    first: u32,
    last: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    action: DecisionAction,
    target_type: DecisionTarget,
    target_id: Uuid,
    reason: Option<ReasonCode>,
}

#[derive(Deserialize)]
struct Message {
    text: String,
}

enum Content {
    Chapters(Chapters),
    Decision(Decision),
    System(Message),
}

fn read<T: DeserializeOwned>(payload: &serde_json::Value) -> Result<T, AppError> {
    T::deserialize(payload).map_err(|e| AppError::internal(e.into()))
}

fn content(row: &Row) -> Result<Content, AppError> {
    Ok(match row.kind.as_str() {
        "new_chapters" => Content::Chapters(read(&row.payload)?),
        "decision" => Content::Decision(read(&row.payload)?),
        _ => Content::System(read(&row.payload)?),
    })
}

/// The stories, chapters and comments that the lines of one page name.
struct Known {
    chapters: HashMap<ChapterId, ChapterRef>,
    comments: HashMap<CommentId, StoryId>,
    stories: HashMap<StoryId, StoryRef>,
}

impl Known {
    /// At most three queries; what has nothing to ask for asks nothing.
    async fn load(conn: &mut PgConnection, lines: &[Content]) -> Result<Self, AppError> {
        let (mut chapters, mut comments) = (Vec::new(), Vec::new());
        for content in lines {
            if let Content::Decision(decision) = content {
                let id = decision.target_id;
                match decision.target_type {
                    DecisionTarget::Chapter => chapters.push(ChapterId::from_uuid(id)),
                    DecisionTarget::Comment => comments.push(CommentId::from_uuid(id)),
                    DecisionTarget::Story | DecisionTarget::User => {}
                }
            }
        }
        let mut found = Vec::new();
        for chapter in chapters {
            found.extend(catalog::api::chapter_refs(conn, &[chapter]).await?);
        }
        let chapters = found;
        let comments = community::api::comment_refs(conn, &comments).await?;
        let mut known = Self {
            chapters: chapters.into_iter().map(|c| (c.id, c)).collect(),
            comments: comments.into_iter().map(|c| (c.id, c.story)).collect(),
            stories: HashMap::new(),
        };
        let stories: Vec<StoryId> = lines.iter().filter_map(|line| known.story(line)).collect();
        let stories = catalog::api::story_refs(conn, &stories).await?;
        known.stories = stories.into_iter().map(|s| (s.id, s)).collect();
        Ok(known)
    }

    fn story(&self, content: &Content) -> Option<StoryId> {
        match content {
            Content::Chapters(chapters) => Some(chapters.story_id),
            Content::Decision(decision) => match decision.target_type {
                DecisionTarget::Story => Some(StoryId::from_uuid(decision.target_id)),
                DecisionTarget::Chapter => self
                    .chapters
                    .get(&ChapterId::from_uuid(decision.target_id))
                    .map(|chapter| chapter.story_id),
                DecisionTarget::Comment => self
                    .comments
                    .get(&CommentId::from_uuid(decision.target_id))
                    .copied(),
                DecisionTarget::User => None,
            },
            Content::System(_) => None,
        }
    }

    /// The page of the target of a decision, if everybody can see it.
    fn path(&self, decision: &Decision, story: &StoryRef) -> Option<String> {
        if !story.visible {
            return None;
        }
        let page = format!("/truyen/{}", story.slug);
        match decision.target_type {
            DecisionTarget::Story => Some(page),
            DecisionTarget::Chapter => self
                .chapters
                .get(&ChapterId::from_uuid(decision.target_id))
                .filter(|chapter| chapter.visible)
                .and_then(|chapter| chapter.number)
                .map(|number| format!("{page}/chuong-{number}")),
            DecisionTarget::Comment | DecisionTarget::User => None,
        }
    }
}

/// The lines as this reader sees them now.
pub(super) async fn shown(
    conn: &mut PgConnection,
    reader: UserId,
    rows: &[Row],
) -> Result<Vec<NoticeDto>, AppError> {
    let contents: Vec<Content> = rows.iter().map(content).collect::<Result<_, _>>()?;
    let known = Known::load(conn, &contents).await?;
    let lines = rows.iter().zip(contents).map(|(row, content)| {
        let story = known
            .story(&content)
            .and_then(|story| known.stories.get(&story));
        let mut line = NoticeDto {
            id: row.id,
            kind: NoticeKindDto::System,
            at: Timestamp::from_offset(row.created_at),
            read: row.read,
            title: None,
            path: None,
            first: None,
            last: None,
            action: None,
            text: None,
        };
        fill(&mut line, &known, reader, story, content);
        line
    });
    Ok(lines.collect())
}

fn fill(
    notice: &mut NoticeDto,
    known: &Known,
    reader: UserId,
    story: Option<&StoryRef>,
    content: Content,
) {
    match content {
        Content::Chapters(chapters) => {
            notice.kind = NoticeKindDto::NewChapters;
            if let Some(story) = story.filter(|story| story.visible) {
                notice.title = Some(story.title.clone());
                notice.path = Some(format!("/truyen/{}/chuong-{}", story.slug, chapters.first));
                notice.first = Some(chapters.first);
                notice.last = Some(chapters.last);
            }
        }
        Content::Decision(decision) => {
            notice.kind = NoticeKindDto::Decision;
            // An author must recognise what was hidden.
            if let Some(story) = story.filter(|s| s.author_id == reader || !s.slug.is_empty()) {
                notice.title = Some(story.title.clone());
                notice.path = known.path(&decision, story);
            }
            notice.action = line(decision.action, decision.target_type).map(str::to_owned);
            notice.text = decision.reason.map(|reason| reason.text().to_owned());
        }
        Content::System(message) => notice.text = Some(message.text),
    }
}
