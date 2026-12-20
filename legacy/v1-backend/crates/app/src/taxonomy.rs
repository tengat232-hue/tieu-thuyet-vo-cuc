//! Genre & tag (taxonomy) use-cases.
//!
//! Genres are a controlled vocabulary (admin-managed). Tags are free-form:
//! authors attach any label; missing tags are auto-created.

use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use ttvc_domain::*;
use ttvc_ports::DbAdapter;

use crate::audit::audit;

/// A genre tree node: parent with children + approved story counts.
#[derive(Debug, Clone)]
pub struct GenreNode {
    pub genre: Genre,
    pub story_count: i64,
    pub children: Vec<GenreNode>,
}

/// Build the 2-level genre tree with per-genre approved story counts.
pub async fn genre_tree(db: &Arc<dyn DbAdapter>) -> Result<Vec<GenreNode>, AppError> {
    let genres = db.list_genres().await?;
    let counts = db.genre_story_counts().await?;
    let mut children_of: HashMap<GenreId, Vec<Genre>> = HashMap::new();
    let mut roots: Vec<Genre> = Vec::new();
    for g in genres {
        match g.parent_id {
            Some(pid) => children_of.entry(pid).or_default().push(g),
            None => roots.push(g),
        }
    }
    Ok(roots
        .into_iter()
        .map(|root| {
            let children = children_of
                .remove(&root.id)
                .unwrap_or_default()
                .into_iter()
                .map(|c| GenreNode {
                    story_count: counts.get(&c.id).copied().unwrap_or(0),
                    genre: c,
                    children: Vec::new(),
                })
                .collect();
            GenreNode {
                story_count: counts.get(&root.id).copied().unwrap_or(0),
                genre: root,
                children,
            }
        })
        .collect())
}

/// Genre detail page data: genre + its approved stories.
pub async fn genre_detail(
    db: &Arc<dyn DbAdapter>,
    slug: &str,
    limit: i64,
    offset: i64,
) -> Result<(Genre, Vec<Story>), AppError> {
    let genre = db
        .find_genre_by_slug(slug)
        .await?
        .ok_or_else(|| AppError::NotFound("thể loại".into()))?;
    let stories = db
        .stories_by_genre(genre.id, limit.clamp(1, 100), offset.max(0))
        .await?;
    Ok((genre, stories))
}

pub async fn popular_tags(db: &Arc<dyn DbAdapter>, limit: i64) -> Result<Vec<Tag>, AppError> {
    db.popular_tags(limit.clamp(1, 100)).await
}

/// Attach free-form tags to a story (owner or admin).
///
/// - Each tag is normalized (trim + lowercase, 1–30 chars).
/// - Missing tags are auto-created — authors are never limited to a list.
/// - A story holds at most 10 tags.
pub async fn set_tags(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    story_id: StoryId,
    raw_tags: Vec<String>,
) -> Result<Vec<Tag>, AppError> {
    let story = db
        .find_story(story_id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;
    let bypassed = actor.is_admin() && story.author_id != actor.user_id;
    story.check_owner(actor)?;

    if raw_tags.len() > 10 {
        return Err(AppError::BadRequest("tối đa 10 nhãn mỗi truyện".into()));
    }
    let mut names: Vec<String> = Vec::new();
    for raw in &raw_tags {
        let name = normalize_tag_name(raw)?;
        if !names.contains(&name) {
            names.push(name);
        }
    }

    let mut tag_ids: Vec<TagId> = Vec::new();
    for name in &names {
        let tag = match db.find_tag_by_name(name).await? {
            Some(t) => t,
            None => {
                let slug = name.replace(|c: char| c.is_whitespace(), "-");
                match db.create_tag(name, &slug).await {
                    Ok(created) => {
                        tracing::info!(
                            event = "tag.create",
                            tag_id = %created.id,
                            name = %name,
                            "author created a new free-form tag"
                        );
                        created
                    }
                    // Lost a race with another request creating the same tag.
                    Err(AppError::Conflict(_)) => db
                        .find_tag_by_name(name)
                        .await?
                        .ok_or_else(|| AppError::internal("tag vừa tạo nhưng không tìm thấy"))?,
                    Err(e) => return Err(e),
                }
            }
        };
        if tag.status != TagStatus::Active {
            return Err(AppError::BadRequest(format!(
                "nhãn '{name}' không khả dụng"
            )));
        }
        tag_ids.push(tag.id);
    }

    let tags = db.set_story_tags(story_id, &tag_ids).await?;
    if bypassed {
        audit(
            db,
            actor.user_id,
            "story.tags.bypass",
            json!({ "story_id": story_id.to_string() }),
        )
        .await?;
    }
    Ok(tags)
}

/// Remove one tag from a story (owner or admin).
pub async fn remove_tag(
    db: &Arc<dyn DbAdapter>,
    actor: &Actor,
    story_id: StoryId,
    tag_name: &str,
) -> Result<(), AppError> {
    let story = db
        .find_story(story_id)
        .await?
        .ok_or_else(|| AppError::NotFound("truyện".into()))?;
    story.check_owner(actor)?;
    let name = normalize_tag_name(tag_name)?;
    let tag = db
        .find_tag_by_name(&name)
        .await?
        .ok_or_else(|| AppError::NotFound("nhãn".into()))?;
    db.remove_story_tag(story_id, tag.id).await
}
