//! Reference for the proof of the CT-01 pack. Never merged.
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, HashMap};

use kernel::{AppError, Cursor, StoryId, Timestamp};
use platform::AppState;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{VISIBLE, genres, list};
use crate::api::{db_err, public_story_by_slug, story_cards};
use crate::http::stories::valid_slug;

fn check(slug: &str) -> Result<(), AppError> {
    if valid_slug(slug) {
        return Ok(());
    }
    let fields = BTreeMap::from([("slug".to_owned(), "must match ^[a-z0-9-]{1,80}$")]);
    Err(AppError::invalid("catalog.bad_slug", fields))
}

/// A story that readers may see, by its current or an old address.
pub async fn find(conn: &mut PgConnection, slug: &str) -> Result<(StoryId, String), AppError> {
    let row: Option<(Uuid, String, bool, bool, bool)> = sqlx::query_as(&format!(
        "select s.id, s.slug::text, {VISIBLE}, s.review_state = 'hidden' and s.deleted_at is null
             and s.first_published_at is not null, s.review_state = 'draft'
         from catalog.stories s
         where s.id = coalesce((select id from catalog.stories where slug = $1::citext),
             (select story_id from catalog.story_slug_history where slug = $1::citext))"
    ))
    .bind(slug)
    .fetch_optional(conn)
    .await
    .map_err(db_err)?;
    match row {
        Some((id, slug, true, _, _)) => Ok((StoryId::from_uuid(id), slug)),
        Some((_, _, _, _, true)) => Err(AppError::forbidden("catalog.story_not_found")),
        Some((_, _, _, true, _)) => Err(AppError {
            status: 410,
            ..AppError::not_found("story.gone")
        }),
        _ => Err(AppError::not_found("catalog.story_not_found")),
    }
}

pub async fn story(state: &AppState, asked: &str) -> Result<Value, AppError> {
    check(asked)?;
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let (id, slug) = find(&mut conn, asked).await?;
    if slug != asked {
        let next: Option<String> = sqlx::query_scalar(
            "select n.slug::text from catalog.story_slug_history h
             join catalog.story_slug_history n on n.story_id = h.story_id and n.ctid > h.ctid
             where h.slug = $1::citext order by n.ctid limit 1",
        )
        .bind(asked)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?;
        return Ok(json!({"redirect": next.unwrap_or(slug)}));
    }
    let missing = || AppError::not_found("catalog.story_not_found");
    let story = public_story_by_slug(&mut conn, &slug)
        .await?
        .ok_or_else(missing)?;
    let cards = story_cards(&mut conn, &[id]).await?;
    let mut body = json!(cards.first().ok_or_else(missing)?);
    let shut = genres::blocked(&mut conn).await?;
    let (first, followers, comments): (Option<OffsetDateTime>, i32, i32) = sqlx::query_as(
        "select coalesce(s.first_published_at, (select min(published_at) from catalog.chapters
                 where story_id = s.id and state = 'published')),
             coalesce(k.follower_count, 0), coalesce(k.comment_count, 0)
         from catalog.stories s left join catalog.story_counters k on k.story_id = s.id
         where s.id = $1",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let names = |rows: Vec<(String, String)>| -> Vec<Value> {
        let open = rows.iter().filter(|(slug, _)| !shut.contains(slug));
        open.map(|(slug, name)| json!({"slug": slug, "name": name}))
            .collect()
    };
    let of_genres: Vec<(String, String)> = sqlx::query_as(
        "select g.slug, g.name from catalog.genres g join catalog.story_genres l
             on l.genre_id = g.id where l.story_id = $1 order by g.sort_order, g.id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let of_tags: Vec<(String, String)> = sqlx::query_as(
        "select t.slug::text, t.name from catalog.tags t join catalog.story_tags l
             on l.tag_id = t.id where l.story_id = $1 order by t.slug",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let genre_names: Vec<Value> = of_genres
        .iter()
        .map(|(slug, name)| json!({"slug": slug, "name": name}))
        .collect();
    let chapters: Vec<Value> = story
        .chapters
        .iter()
        .map(|c| json!({"number": c.number, "title": c.title, "publishedAt": c.published_at}))
        .collect();
    body["synopsis"] = json!(story.synopsis);
    body["wordCount"] = json!(story.word_count);
    body["chapters"] = json!(chapters);
    body["genres"] = json!(genre_names);
    body["tags"] = json!(names(of_tags));
    let first = first.map_or(story.last_chapter_at, Timestamp::from_offset);
    body["firstPublishedAt"] = json!(first);
    body["followerCount"] = json!(followers);
    body["commentCount"] = json!(comments);
    Ok(body)
}

#[derive(Serialize, Deserialize)]
struct After {
    number: i32,
}

pub async fn chapters(
    state: &AppState,
    slug: &str,
    query: &HashMap<String, String>,
) -> Result<Value, AppError> {
    check(slug)?;
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let (id, _) = find(&mut conn, slug).await?;
    let mut wrong = BTreeMap::new();
    let limit = list::limit(query.get("limit"), 1_000, 1_000, &mut wrong);
    if !wrong.is_empty() {
        return Err(AppError::invalid("catalog.bad_filter", wrong));
    }
    let after = match query.get("cursor") {
        None => 0,
        Some(raw) => Cursor::from_raw(raw).decode::<After>()?.number,
    };
    let rows: Vec<(Uuid, i32, String, OffsetDateTime, i32)> = sqlx::query_as(
        "select id, number, title, published_at, word_count from catalog.chapters
         where story_id = $1 and state = 'published' and number > $2 order by number limit $3",
    )
    .bind(id)
    .bind(after)
    .bind(limit + 1)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let shown = &rows[..rows.len().min(limit as usize)];
    let next = (rows.len() > shown.len()).then(|| {
        Cursor::encode(&After {
            number: shown[shown.len() - 1].1,
        })
    });
    let items: Vec<Value> = shown
        .iter()
        .map(|(id, number, title, at, words)| {
            json!({"id": id, "number": number, "title": title,
                "publishedAt": Timestamp::from_offset(*at), "wordCount": words})
        })
        .collect();
    Ok(json!({"items": items, "nextCursor": next}))
}

pub async fn thread(state: &AppState, slug: &str) -> Result<Value, AppError> {
    check(slug)?;
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let (id, _) = find(&mut conn, slug).await?;
    let count: i64 = sqlx::query_scalar(
        "select count(*) from catalog.chapters where story_id = $1 and state = 'published'",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await
    .map_err(db_err)?;
    let rows: Vec<(i32, String)> = sqlx::query_as(
        "select c.number, m.title from catalog.story_milestones m
         join catalog.chapters c on c.id = m.chapter_id
         where m.story_id = $1 and c.state = 'published' order by m.position",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let milestones: Vec<Value> = rows
        .iter()
        .map(|(number, title)| json!({"number": number, "title": title}))
        .collect();
    Ok(json!({"chapterCount": count, "milestones": milestones}))
}
