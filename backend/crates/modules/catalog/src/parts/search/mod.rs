//! `search` part (CT-05): words, the rows of `story_search` and the job that keeps them
//! right. The questions are in `find`.

mod find;
mod known;

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::time::Duration;

use axum::Router;
use kernel::text::normalize_vi;
use kernel::{AppError, StoryId, slugify};
use platform::jobs::{JobContext, JobError, JobHandlerDef, ScheduleDef};
use platform::{AppState, ModuleDef, with_tx};
use sqlx::PgConnection;
use time::OffsetDateTime;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::api::public::covers;
use crate::api::{Cover, SuggestEntry, db_err};
use crate::parts::genres::{VISIBLE, blocked_slugs};

pub(crate) use find::find;
#[cfg(feature = "testing")]
pub(crate) use known::forget as forget_known_words;

const MOST_CHARACTERS: usize = 100;
const MOST_WORDS: usize = 8;
const MOST_ENTRIES: u32 = 1_000;
/// Stories that the job looks at together.
const BATCH: i64 = 1_000;

pub(crate) fn words(text: &str) -> Vec<String> {
    normalize_vi(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.contains(char::is_alphabetic))
        .map(str::to_owned)
        .collect()
}

fn joined(text: &str) -> String {
    words(text).join(" ")
}

pub(crate) fn check_question(text: &str) -> Result<Vec<String>, &'static str> {
    if text.trim().nfc().count() > MOST_CHARACTERS {
        return Err("too_long");
    }
    let words = words(text);
    if words.len() > MOST_WORDS {
        return Err("too_many_words");
    }
    Ok(words)
}

/// The rows as they have to be, one array for each column.
#[derive(Default)]
struct Rows {
    ids: Vec<Uuid>,
    titles: Vec<String>,
    pen_names: Vec<String>,
    tags: Vec<String>,
    synopses: Vec<String>,
    last: Vec<Option<OffsetDateTime>>,
}

/// The document of a row of `Rows`, `t`.
const DOC: &str = "setweight(to_tsvector('simple', t.title), 'A') \
    || setweight(to_tsvector('simple', t.pen_name), 'B') \
    || setweight(to_tsvector('simple', t.tags), 'C') \
    || setweight(to_tsvector('simple', t.synopsis), 'D')";
const ROWS: &str = "unnest($1::uuid[], $2::text[], $3::text[], $4::text[], $5::text[], \
    $6::timestamptz[]) t (id, title, pen_name, tags, synopsis, last_chapter_at)";

/// What the tables say now about those of the stories that readers may see.
async fn rows_of(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Rows, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        title: String,
        pen_name: String,
        synopsis: String,
        tags: Vec<String>,
        last_chapter_at: Option<OffsetDateTime>,
    }
    let blocked = blocked_slugs(conn).await?;
    let found: Vec<Row> = sqlx::query_as(&format!(
        "select s.id, s.title, a.pen_name::text as pen_name, s.synopsis, \
             array(select t.name from catalog.story_tags l \
                 join catalog.tags t on t.id = l.tag_id \
                 where l.story_id = s.id order by t.slug) as tags, \
             s.last_chapter_at \
         from catalog.stories s \
         join catalog.author_profiles a on a.user_id = s.author_id \
         where s.id = any($1) and {VISIBLE}"
    ))
    .bind(ids)
    .fetch_all(conn)
    .await
    .map_err(db_err)?;
    let mut rows = Rows::default();
    for mut row in found {
        row.tags.retain(|name| !blocked.contains(&slugify(name)));
        rows.ids.push(row.id);
        rows.titles.push(joined(&row.title));
        rows.pen_names.push(joined(&row.pen_name));
        rows.tags.push(joined(&row.tags.join(" ")));
        rows.synopses.push(joined(&row.synopsis));
        rows.last.push(row.last_chapter_at);
    }
    Ok(rows)
}

/// Puts the rows of these stories right. The caller holds the stories, or has just
/// changed them in the same transaction.
pub(crate) async fn write_rows(conn: &mut PgConnection, ids: &[Uuid]) -> Result<(), AppError> {
    let rows = rows_of(conn, ids).await?;
    sqlx::query(
        "delete from catalog.story_search where story_id = any($1) and not story_id = any($2)",
    )
    .bind(ids)
    .bind(&rows.ids)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    // A new row starts with popularity 0; the job gives it its own.
    sqlx::query(&format!(
        "insert into catalog.story_search (story_id, doc, title_norm, last_chapter_at) \
         select t.id, {DOC}, t.title, t.last_chapter_at from {ROWS} \
         on conflict (story_id) do update set doc = excluded.doc, \
             title_norm = excluded.title_norm, last_chapter_at = excluded.last_chapter_at"
    ))
    .bind(&rows.ids)
    .bind(&rows.titles)
    .bind(&rows.pen_names)
    .bind(&rows.tags)
    .bind(&rows.synopses)
    .bind(&rows.last)
    .execute(conn)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Those of the stories whose row is wrong, missing or left over.
async fn wrong_rows(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<Uuid>, AppError> {
    let rows = rows_of(conn, ids).await?;
    sqlx::query_scalar(&format!(
        "select t.id from {ROWS} \
         left join catalog.story_search r on r.story_id = t.id \
         where r.story_id is null or r.title_norm <> t.title \
             or r.last_chapter_at is distinct from t.last_chapter_at or r.doc <> ({DOC}) \
         union all \
         select r.story_id from catalog.story_search r \
         where r.story_id = any($7) and not r.story_id = any($1)"
    ))
    .bind(&rows.ids)
    .bind(&rows.titles)
    .bind(&rows.pen_names)
    .bind(&rows.tags)
    .bind(&rows.synopses)
    .bind(&rows.last)
    .bind(ids)
    .fetch_all(conn)
    .await
    .map_err(db_err)
}

async fn refresh(ctx: &JobContext) -> Result<(), AppError> {
    let mut after = Uuid::nil();
    loop {
        let (ids, wrong) = {
            let mut conn = ctx.db.acquire().await?;
            let ids: Vec<Uuid> = sqlx::query_scalar(
                "select id from catalog.stories where id > $1 order by id limit $2",
            )
            .bind(after)
            .bind(BATCH)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?;
            let wrong = wrong_rows(&mut conn, &ids).await?;
            (ids, wrong)
        };
        let Some(last) = ids.last() else { break };
        after = *last;
        if !wrong.is_empty() {
            rewrite(ctx, &wrong).await?;
        }
    }
    let mut conn = ctx.db.acquire().await?;
    let changed = sqlx::query(&format!(
        "update catalog.story_search r set popularity = n.popularity \
         from (select p.id, case when p.most = 0 then 0 \
                 else round((ln(1 + p.reads) / ln(1 + p.most))::numeric, 9)::float8 \
                 end as popularity \
             from (select s.id, coalesce(k.total_reads, 0)::float8 as reads, \
                     max(coalesce(k.total_reads, 0)) over ()::float8 as most \
                 from catalog.stories s \
                 left join catalog.story_counters k on k.story_id = s.id \
                 where {VISIBLE}) p) n \
         where r.story_id = n.id and r.popularity <> n.popularity"
    ))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    tracing::info!(popularity = changed.rows_affected(), "search rows refreshed");
    Ok(())
}

/// The stories are held first, so none of them is hidden between the reading and the
/// writing of its row.
async fn rewrite(ctx: &JobContext, ids: &[Uuid]) -> Result<(), AppError> {
    let ids = ids.to_vec();
    with_tx(&ctx.db, |tx| {
        Box::pin(async move {
            sqlx::query("select id from catalog.stories where id = any($1) order by id")
                .bind(&ids)
                .execute(&mut *tx)
                .await
                .map_err(db_err)?;
            write_rows(tx, &ids).await
        })
    })
    .await
}

fn refresh_job(
    ctx: JobContext,
    _payload: serde_json::Value,
) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send>> {
    Box::pin(async move { refresh(&ctx).await.map_err(JobError::from) })
}

pub(crate) async fn suggest_entries(
    conn: &mut PgConnection,
    after: Option<StoryId>,
    limit: u32,
) -> Result<Vec<SuggestEntry>, AppError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        slug: String,
        title: String,
        pen_name: String,
        total_reads: i64,
        cover_media_id: Option<Uuid>,
    }
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "select s.id, s.slug::text as slug, s.title, a.pen_name::text as pen_name, \
             coalesce(k.total_reads, 0) as total_reads, s.cover_media_id \
         from catalog.stories s \
         join catalog.author_profiles a on a.user_id = s.author_id \
         left join catalog.story_counters k on k.story_id = s.id \
         where s.id > $1 and {VISIBLE} order by s.id limit $2"
    ))
    .bind(after.map_or_else(Uuid::nil, |id| id.as_uuid()))
    .bind(i64::from(limit.max(MOST_ENTRIES)))
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let wanted: Vec<Option<Uuid>> = rows.iter().map(|row| row.cover_media_id).collect();
    let covers = if wanted.iter().any(Option::is_some) {
        covers(conn, &wanted).await?
    } else {
        vec![None; rows.len()]
    };
    let entries = rows.into_iter().zip(covers).map(|(row, cover)| SuggestEntry {
        story_id: StoryId::from_uuid(row.id),
        slug: row.slug,
        title: row.title,
        pen_name: row.pen_name,
        total_reads: row.total_reads,
        cover: cover.map(|c| Cover {
            s: c.s,
            m: c.m,
            l: c.l,
            color: c.color,
        }),
    });
    Ok(entries.collect())
}

/// Insert, delete, replace or swap two neighbours: exactly one of them.
fn one_edit(one: &str, two: &str) -> bool {
    let (one, two): (Vec<char>, Vec<char>) = (one.chars().collect(), two.chars().collect());
    if one == two {
        return false;
    }
    let same = one.iter().zip(&two).take_while(|(a, b)| a == b).count();
    match (&one[same..], &two[same..]) {
        ([], rest) | (rest, []) => rest.len() == 1,
        ([a, one @ ..], [b, two @ ..]) => {
            let replaced = one == two;
            let deleted = one.split_first() == Some((b, two));
            let inserted = two.split_first() == Some((a, one));
            let crossed = one.first() == Some(b) && two.first() == Some(a);
            replaced || deleted || inserted || (crossed && one[1..] == two[1..])
        }
    }
}

/// For every word of the question the known words next to it, by the place of the word.
fn neighbours(words: &[String], known: &HashSet<String>) -> Corrections {
    let mut found = Corrections::new();
    for (place, word) in words.iter().enumerate() {
        if word.chars().count() < 3 {
            continue;
        }
        let near = known.iter().filter(|known| one_edit(word, known));
        let mut near: Vec<String> = near.cloned().collect();
        near.sort();
        found.insert(place, near);
    }
    found
}

type Corrections = HashMap<usize, Vec<String>>;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
}

#[derive(utoipa::OpenApi)]
#[openapi()]
struct Api;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "catalog",
        routes,
        openapi,
        jobs: &[JobHandlerDef {
            kind: "catalog.refresh_search",
            handler: refresh_job,
            timeout: Duration::from_secs(300),
        }],
        subscriptions: &[],
        schedules: &[ScheduleDef {
            kind: "catalog.refresh_search",
            every: Some(Duration::from_secs(600)),
            cron_utc: None,
        }],
        error_codes: &[],
        background: &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    /// CN-02 declared routes of this part answer 501 until built; a later
    /// module replaces only its own lines here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn declared_routes_answer_not_built() {
        let t = PartTest::new(routes, openapi).await;
        t.no_routes().await;
    }
}
