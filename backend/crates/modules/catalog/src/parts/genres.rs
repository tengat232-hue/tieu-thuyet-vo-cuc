//! Reference for the proof of the CT-01 pack. Never merged.
#![allow(clippy::pedantic, dead_code)]

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use governance::api::{SettingKey, setting};
use kernel::{AppError, slugify};
use platform::{AppState, BackgroundDef, ModuleDef};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::VISIBLE;
use crate::api::db_err;

type Cached = Option<HashMap<&'static str, (i64, Value)>>;
static CACHE: Mutex<Cached> = Mutex::new(None);

#[rustfmt::skip]
const SEED: [(i16, Option<i16>, &str); 29] = [
    (1, None, "Tiên hiệp"), (2, None, "Huyền huyễn"), (3, None, "Kiếm hiệp"),
    (4, None, "Đô thị"), (5, None, "Ngôn tình"), (6, None, "Khoa huyễn"),
    (7, None, "Lịch sử"), (8, None, "Kinh dị"), (9, None, "Phiêu lưu"),
    (10, Some(1), "Tu chân"), (11, Some(1), "Hồng hoang"), (12, Some(2), "Dị giới"),
    (13, Some(2), "Cao võ"), (14, Some(2), "Hệ thống"), (15, Some(3), "Võ lâm"),
    (16, Some(4), "Đời thường"), (17, Some(4), "Dị năng"), (18, Some(4), "Thương trường"),
    (19, Some(4), "Thanh xuân vườn trường"), (20, Some(5), "Ngôn tình hiện đại"), (21, Some(5), "Ngôn tình cổ đại"),
    (22, Some(5), "Xuyên không"), (23, Some(5), "Trọng sinh"), (24, Some(6), "Mạt thế"),
    (25, Some(6), "Võng du"), (26, Some(7), "Quân sự"), (27, Some(7), "Dã sử"),
    (28, Some(8), "Linh dị"), (29, Some(8), "Trinh thám"),
];

const BACKGROUND: &[BackgroundDef] = &[BackgroundDef {
    name: "catalog.genre_seed",
    run: |state, _| {
        Box::pin(async move {
            if let Err(err) = seed(&state).await {
                tracing::error!(error = %err, "the genres are not seeded");
            }
        })
    },
}];

pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes: |r| r,
        openapi: utoipa::openapi::OpenApi::default,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: BACKGROUND,
    }
}

async fn seed(state: &AppState) -> Result<(), AppError> {
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let ids: Vec<i16> = SEED.iter().map(|g| g.0).collect();
    let parents: Vec<Option<i16>> = SEED.iter().map(|g| g.1).collect();
    let names: Vec<&str> = SEED.iter().map(|g| g.2).collect();
    let slugs: Vec<String> = names.iter().map(|name| slugify(name)).collect();
    sqlx::query(
        "insert into catalog.genres as g (id, parent_id, slug, name, sort_order)
         select id, parent, slug, name, id
         from unnest($1::smallint[], $2::smallint[], $3::text[], $4::text[])
             u (id, parent, slug, name) order by id
         on conflict (id) do update set parent_id = excluded.parent_id, slug = excluded.slug,
             name = excluded.name, sort_order = excluded.sort_order
         where (g.parent_id, g.slug, g.name, g.sort_order) is distinct from
             (excluded.parent_id, excluded.slug, excluded.name, excluded.sort_order)",
    )
    .bind(ids)
    .bind(parents)
    .bind(slugs)
    .bind(names)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

pub fn clear_caches() {
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

fn window(state: &AppState) -> i64 {
    state.clock.now().as_offset().unix_timestamp() / 300
}

fn cached(state: &AppState, key: &str) -> Option<Value> {
    let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let (at, value) = cache.as_ref()?.get(key)?;
    (*at == window(state)).then(|| value.clone())
}

fn keep(state: &AppState, key: &'static str, value: &Value) {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let entries = cache.get_or_insert_with(HashMap::new);
    entries.insert(key, (window(state), value.clone()));
}

pub async fn tree(state: &AppState) -> Result<Value, AppError> {
    if let Some(value) = cached(state, "genres") {
        return Ok(value);
    }
    let rows: Vec<(i16, Option<i16>, String, String, i64)> = sqlx::query_as(&format!(
        "select g.id, g.parent_id, g.slug::text, g.name,
             (select count(distinct l.story_id) from catalog.genres f
              join catalog.story_genres l on l.genre_id = f.id
              join catalog.stories s on s.id = l.story_id
              where (f.id = g.id or f.parent_id = g.id) and {VISIBLE})
         from catalog.genres g order by g.sort_order, g.id"
    ))
    .fetch_all(state.db.pool())
    .await
    .map_err(db_err)?;
    let level = |parent: Option<i16>| rows.iter().filter(move |row| row.1 == parent);
    let items: Vec<Value> = level(None)
        .map(|top| {
            let children: Vec<Value> = level(Some(top.0))
                .map(|g| json!({"id": g.0, "slug": g.2, "name": g.3, "storyCount": g.4}))
                .collect();
            json!({"id": top.0, "slug": top.2, "name": top.3, "storyCount": top.4,
                "children": children})
        })
        .collect();
    let value = json!({"items": items});
    keep(state, "genres", &value);
    Ok(value)
}

/// The slugs of the blocked tags.
pub async fn blocked(conn: &mut PgConnection) -> Result<HashSet<String>, AppError> {
    let texts: Vec<String> = setting(conn, SettingKey::CatalogBlockedTags).await?;
    Ok(texts.iter().map(|text| slugify(text)).collect())
}

pub async fn popular(state: &AppState) -> Result<Value, AppError> {
    if let Some(value) = cached(state, "tags") {
        return Ok(value);
    }
    let mut conn = state.db.pool().acquire().await.map_err(db_err)?;
    let shut: Vec<String> = blocked(&mut conn).await?.into_iter().collect();
    let rows: Vec<(String, String, i64)> = sqlx::query_as(&format!(
        "select t.slug::text, t.name, count(*) from catalog.tags t
         join catalog.story_tags l on l.tag_id = t.id
         join catalog.stories s on s.id = l.story_id
         where {VISIBLE} and t.slug::text <> all($1)
         group by t.id order by 3 desc, t.slug::text collate \"C\" limit 100"
    ))
    .bind(shut)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|(slug, name, count)| json!({"slug": slug, "name": name, "storyCount": count}))
        .collect();
    let value = json!({"items": items});
    keep(state, "tags", &value);
    Ok(value)
}

pub async fn ensure_tags(conn: &mut PgConnection, names: &[&str]) -> Result<Vec<Uuid>, AppError> {
    let slugs: Vec<String> = names.iter().map(|name| slugify(name)).collect();
    let mut seen = BTreeSet::new();
    let mut new: Vec<(&String, &str)> = Vec::new();
    for (slug, name) in slugs.iter().zip(names) {
        if seen.insert(slug) {
            new.push((slug, name));
        }
    }
    new.sort_unstable();
    for (slug, name) in new {
        sqlx::query(
            "insert into catalog.tags (id, slug, name) values ($1, $2, $3) on conflict do nothing",
        )
        .bind(Uuid::now_v7())
        .bind(slug)
        .bind(name)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    }
    let rows: Vec<(String, Uuid)> =
        sqlx::query_as("select slug::text, id from catalog.tags where slug::text = any($1)")
            .bind(&slugs)
            .fetch_all(conn)
            .await
            .map_err(db_err)?;
    let ids: HashMap<String, Uuid> = rows.into_iter().collect();
    Ok(slugs.iter().map(|slug| ids[slug]).collect())
}
