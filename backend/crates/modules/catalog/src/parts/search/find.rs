//! Finding stories: candidates from `story_search`, one wrong letter, order and pages.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use kernel::{AppError, Cursor, StoryId, Timestamp, slugify};
use serde::{Deserialize, Serialize};
use sqlx::{Acquire, PgConnection, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{check_question, neighbours};
use crate::api::public::{bad_cursor, bad_filter, filter_hash};
use crate::api::{
    Found, LengthFilter, SearchQuery, SortOrder, StoryHit, StoryProgress, db_err, story_cards,
};
use crate::parts::genres::{VISIBLE, blocked_slugs};

/// Fewer right results than this, and a wrong letter is looked for.
const ENOUGH: usize = 6;
/// So many of the most popular matches are looked at, for each of the two ways.
const CANDIDATES: usize = 500;

/// One way to read the question: its words, and whether the last is only a beginning.
struct Reading {
    words: Vec<String>,
    open: bool,
}

impl Reading {
    fn text(&self) -> String {
        self.words.join(" ")
    }

    /// Words hold only letters and digits, so nothing here is an operator.
    fn query(&self) -> String {
        let end = if self.open { ":*" } else { "" };
        format!("{}{end}", self.words.join(" & "))
    }
}

/// The filters, looked up in the tables.
struct Filters {
    genres: Option<Vec<i16>>,
    tag: Option<Uuid>,
    progress: Option<StoryProgress>,
    chapters: (i32, i32),
}

/// The place of a story in the order: the smallest comes first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Place {
    corrected: bool,
    other_title: bool,
    value: Reverse<i64>,
    id: Reverse<Uuid>,
}

/// A found story and the corrected question that found it.
type Placed = (Place, Option<String>);

#[derive(Serialize, Deserialize)]
struct SearchCursor {
    place: Place,
    /// The moment of the first page, in microseconds since 1970.
    at: i64,
    hash: u64,
}

#[derive(sqlx::FromRow)]
struct Fact {
    story_id: Uuid,
    title_norm: String,
    popularity: f64,
    last_chapter_at: Option<OffsetDateTime>,
    first_published_at: Option<OffsetDateTime>,
    list_reads: i64,
    list_rating: f64,
}

struct Hit {
    fact: Fact,
    exact_title: bool,
    score: i64,
    reading: String,
}

fn micros(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000).unwrap_or(i64::MAX)
}

/// The bits of numbers from 0 on are in the order of the numbers.
fn ordered(value: f64) -> i64 {
    i64::try_from(value.max(0.0).to_bits()).unwrap_or(0)
}

fn score(rank: f64, fact: &Fact, at: OffsetDateTime) -> i64 {
    let fresh = fact.last_chapter_at.map_or(0.0, |last| {
        let days = (at - last).as_seconds_f64().max(0.0) / 86_400.0;
        0.5_f64.powf(days / 30.0)
    });
    let value = rank * (1.0 + 0.5 * fact.popularity) * (1.0 + 0.2 * fresh);
    ordered((value * 1e9).round() / 1e9)
}

impl Hit {
    fn place(&self, sort: SortOrder, corrected: bool) -> Place {
        let time = |at: Option<OffsetDateTime>| at.map_or(i64::MIN, micros);
        let value = match sort {
            SortOrder::Relevance => self.score,
            SortOrder::Updated => time(self.fact.last_chapter_at),
            SortOrder::New => time(self.fact.first_published_at),
            SortOrder::Reads => self.fact.list_reads,
            SortOrder::Rating => ordered(self.fact.list_rating),
        };
        Place {
            corrected,
            other_title: sort == SortOrder::Relevance && !self.exact_title,
            value: Reverse(value),
            id: Reverse(self.fact.story_id),
        }
    }
}

/// `None` when nothing can fit, as for an unknown genre.
async fn filters(
    conn: &mut PgConnection,
    query: &SearchQuery,
) -> Result<Option<Filters>, AppError> {
    let mut found = Filters {
        genres: None,
        tag: None,
        progress: query.progress,
        chapters: match query.length {
            None => (1, i32::MAX),
            Some(LengthFilter::Short) => (1, 99),
            Some(LengthFilter::Medium) => (100, 500),
            Some(LengthFilter::Long) => (501, i32::MAX),
        },
    };
    if let Some(slug) = &query.genre_slug {
        // PostgreSQL has no text with U+0000, and no genre has it either.
        if slug.contains('\0') {
            return Ok(None);
        }
        let ids: Vec<i16> = sqlx::query_scalar(
            "select g.id from catalog.genres g \
             left join catalog.genres p on p.id = g.parent_id \
             where g.slug = $1::citext or p.slug = $1::citext",
        )
        .bind(slug)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        if ids.is_empty() {
            return Ok(None);
        }
        found.genres = Some(ids);
    }
    if let Some(slug) = query.tag_slug.as_deref().map(slugify) {
        if blocked_slugs(conn).await?.contains(&slug) {
            return Ok(None);
        }
        found.tag = sqlx::query_scalar("select id from catalog.tags where slug = $1::citext")
            .bind(slug)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?;
        if found.tag.is_none() {
            return Ok(None);
        }
    }
    Ok(Some(found))
}

/// What the order needs to know about those of the stories that readers may see and that
/// pass the filters.
async fn facts(
    conn: &mut PgConnection,
    ids: &[Uuid],
    filters: &Filters,
) -> Result<Vec<Fact>, AppError> {
    let mut qb: QueryBuilder<'_, Postgres> = QueryBuilder::new(
        "select r.story_id, r.title_norm, r.popularity, s.last_chapter_at, \
             s.first_published_at, s.list_reads, s.list_rating \
         from catalog.story_search r join catalog.stories s on s.id = r.story_id \
         where r.story_id = any(",
    );
    qb.push_bind(ids);
    qb.push(format!(
        ") and {VISIBLE} and s.published_chapter_count between "
    ));
    qb.push_bind(filters.chapters.0);
    qb.push(" and ");
    qb.push_bind(filters.chapters.1);
    if let Some(progress) = filters.progress {
        qb.push(" and s.progress = ");
        qb.push_bind(progress);
    }
    if let Some(genres) = &filters.genres {
        qb.push(
            " and exists (select 1 from catalog.story_genres g \
             where g.story_id = s.id and g.genre_id = any(",
        );
        qb.push_bind(genres);
        qb.push("))");
    }
    if let Some(tag) = filters.tag {
        qb.push(
            " and exists (select 1 from catalog.story_tags t \
             where t.story_id = s.id and t.tag_id = ",
        );
        qb.push_bind(tag);
        qb.push(")");
    }
    qb.build_query_as().fetch_all(conn).await.map_err(db_err)
}

/// The most popular matches whose title fits `pattern`, until `most` of them pass the
/// filters. The answer says whether these are all.
async fn walk(
    conn: &mut PgConnection,
    query: &str,
    pattern: &str,
    most: usize,
    filters: &Filters,
    found: &mut HashMap<Uuid, Fact>,
) -> Result<bool, AppError> {
    let mut after: Option<(f64, Uuid)> = None;
    let mut passed = 0;
    loop {
        // Not kept as a prepared statement: a plan that does not know the words may read
        // everything for a rare one.
        let rows: Vec<(Uuid, f64)> = sqlx::query_as(
            "select r.story_id, r.popularity from catalog.story_search r \
             where r.doc @@ to_tsquery('simple', $1) and r.title_norm like $2 \
                 and ($3::float8 is null or (r.popularity, r.story_id) < ($3, $4)) \
             order by r.popularity desc, r.story_id desc limit 500",
        )
        .bind(query)
        .bind(pattern)
        .bind(after.map(|(popularity, _)| popularity))
        .bind(after.map(|(_, id)| id))
        .persistent(false)
        .fetch_all(&mut *conn)
        .await
        .map_err(db_err)?;
        let ids: Vec<Uuid> = rows.iter().map(|(id, _)| *id).collect();
        let mut facts: HashMap<Uuid, Fact> = facts(conn, &ids, filters)
            .await?
            .into_iter()
            .map(|fact| (fact.story_id, fact))
            .collect();
        for id in &ids {
            if passed == most {
                return Ok(false);
            }
            if let Some(fact) = facts.remove(id) {
                found.insert(*id, fact);
                passed += 1;
            }
        }
        if rows.len() < 500 {
            return Ok(true);
        }
        let last = rows.last();
        after = last.map(|(id, popularity)| (*popularity, *id));
    }
}

/// The stories that one of the readings finds, each with its best reading.
async fn hits(
    conn: &mut PgConnection,
    readings: &[Reading],
    filters: &Filters,
    at: OffsetDateTime,
) -> Result<Vec<Hit>, AppError> {
    if readings.is_empty() {
        return Ok(Vec::new());
    }
    let queries: Vec<String> = readings.iter().map(Reading::query).collect();
    let any = format!("({})", queries.join(") | ("));
    let mut found = HashMap::new();
    let all = walk(conn, &any, "%", CANDIDATES, filters, &mut found).await?;
    if !all && readings.is_empty() {
        for reading in readings {
            let (text, query) = (reading.text(), reading.query());
            let begins = format!("{text}%");
            walk(conn, &query, &begins, CANDIDATES, filters, &mut found).await?;
            walk(conn, &query, &text, usize::MAX, filters, &mut found).await?;
        }
    }
    let ids: Vec<Uuid> = found.keys().copied().collect();
    let ranks: Vec<(Uuid, i64, f64)> = sqlx::query_as(
        "select r.story_id, q.number, \
             ts_rank_cd(r.doc, to_tsquery('simple', q.query), 32)::float8 \
         from catalog.story_search r, unnest($2::text[]) with ordinality q (query, number) \
         where r.story_id = any($1) and r.doc @@ to_tsquery('simple', q.query)",
    )
    .bind(&ids)
    .bind(&queries)
    .persistent(false)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_err)?;
    let texts: Vec<String> = readings.iter().map(Reading::text).collect();
    let mut best: HashMap<Uuid, (bool, Reverse<i64>, &String)> = HashMap::new();
    for (id, number, rank) in ranks {
        let (Some(fact), Ok(number)) = (found.get(&id), usize::try_from(number - 1)) else {
            continue;
        };
        let text = &texts[number];
        let hit = (fact.title_norm != *text, Reverse(score(rank, fact, at)), text);
        best.entry(id)
            .and_modify(|old| *old = (*old).min(hit))
            .or_insert(hit);
    }
    let hits = best.into_iter().filter_map(|(id, (other, score, text))| {
        found.remove(&id).map(|fact| Hit {
            fact,
            exact_title: !other,
            score: score.0,
            reading: text.clone(),
        })
    });
    Ok(hits.collect())
}

fn corrections(words: &[String], known: &HashSet<String>) -> Vec<Reading> {
    let mut readings = Vec::new();
    for (place, near) in neighbours(words, known) {
        for word in near {
            let mut words = words.to_vec();
            words[place] = word;
            readings.push(Reading {
                open: place + 1 < words.len(),
                words,
            });
        }
    }
    readings
}

fn hash(words: &[String], query: &SearchQuery) -> u64 {
    let text = words.join(" ");
    let tag = query.tag_slug.as_deref().map(slugify);
    let rest = format!("{:?} {:?} {:?}", query.progress, query.length, query.sort);
    let genre = query.genre_slug.as_deref();
    filter_hash(&[Some(&text), genre, tag.as_deref(), Some(&rest)])
}

fn nothing() -> Found {
    Found {
        items: Vec::new(),
        corrected: None,
        next_cursor: None,
    }
}

pub(crate) async fn find(
    conn: &mut PgConnection,
    query: &SearchQuery,
    now: Timestamp,
) -> Result<Found, AppError> {
    let words = check_question(&query.text)
        .map_err(|why| bad_filter(BTreeMap::from([("q".to_owned(), why)])))?;
    let hash = hash(&words, query);
    let mut at = micros(now.as_offset());
    let mut after = None;
    if let Some(cursor) = &query.page.cursor {
        let cursor: SearchCursor = cursor.decode()?;
        if cursor.hash != hash {
            return Err(bad_cursor());
        }
        at = cursor.at;
        after = Some(cursor.place);
    }
    let first = OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000)
        .map_err(|_| bad_cursor())?;
    if words.is_empty() {
        return Ok(nothing());
    }

    let mut tx = conn.begin().await.map_err(db_err)?;
    // Every way through these queries has an index; without this the planner may read
    // `stories` as a whole for the 500 candidates.
    sqlx::query("set local enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let Some(filters) = filters(&mut tx, query).await? else {
        return Ok(nothing());
    };
    sqlx::query("select count(*) from catalog.stories where synopsis <> title")
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
    let asked = [Reading { words, open: true }];
    let right = hits(&mut tx, &asked, &filters, first).await?;
    let mut wrong = Vec::new();
    if right.len() < ENOUGH {
        let known = super::known::known(&mut tx, now).await?;
        let readings = corrections(&asked[0].words, &known);
        wrong = hits(&mut tx, &readings, &filters, first).await?;
        wrong.retain(|hit| {
            let id = hit.fact.story_id;
            right.iter().all(|found| found.fact.story_id != id)
        });
    }
    let corrected = wrong
        .iter()
        .min_by_key(|hit| hit.place(SortOrder::Relevance, true))
        .map(|hit| hit.reading.clone());

    let sort = query.sort;
    let right = right.into_iter().map(|hit| (hit.place(sort, false), None));
    let wrong = wrong
        .into_iter()
        .map(|hit| (hit.place(sort, true), Some(hit.reading)));
    let mut all: Vec<Placed> = right
        .chain(wrong)
        .filter(|(place, _)| after.is_none_or(|after| *place > after))
        .collect();
    all.sort();
    let limit = usize::from(query.page.limit.clamp(1, 50));
    let more = all.len() >= limit;
    all.truncate(limit);
    let next_cursor = all.last().filter(|_| more).map(|(place, _)| {
        Cursor::encode(&SearchCursor {
            place: *place,
            at,
            hash,
        })
    });
    let items = cards(&mut tx, all).await?;
    tx.commit().await.map_err(db_err)?;
    Ok(Found {
        items,
        corrected,
        next_cursor,
    })
}

/// The stories of one page as cards, in their order.
async fn cards(conn: &mut PgConnection, page: Vec<Placed>) -> Result<Vec<StoryHit>, AppError> {
    let ids: Vec<StoryId> = page
        .iter()
        .map(|(place, _)| StoryId::from_uuid(place.id.0))
        .collect();
    let cards = story_cards(conn, &ids).await?;
    let mut readings: HashMap<Uuid, Option<String>> = page
        .into_iter()
        .map(|(place, reading)| (place.id.0, reading))
        .collect();
    let hits = cards.into_iter().map(|card| StoryHit {
        corrected: readings.remove(&card.id.as_uuid()).flatten(),
        card,
    });
    Ok(hits.collect())
}
