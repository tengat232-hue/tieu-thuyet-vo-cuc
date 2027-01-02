//! The search once more, slow and simple: it reads every story and every known word.
//!
//! PROTECTED: a module branch must not change this file.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use catalog::api::SortOrder;
use kernel::slugify;
use sqlx::PgConnection;
use uuid::Uuid;

use super::support::{Tale, run, words};

/// The filters of a search: genre, tag, progress, chapters from and to.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    pub genre: Option<i16>,
    pub tag: Option<&'static str>,
    pub progress: Option<&'static str>,
    pub chapters: Option<(i32, i32)>,
}

impl Filter {
    fn keeps(&self, tale: &Tale) -> bool {
        self.genre.is_none_or(|genre| tale.genre == Some(genre))
            && self.tag.is_none_or(|slug| {
                let mut tags = tale.tags.iter();
                tags.any(|(_, name)| slugify(name) == slug)
            })
            && self.progress.is_none_or(|p| tale.progress == p)
            && self
                .chapters
                .is_none_or(|(low, high)| (low..=high).contains(&tale.chapters))
    }
}

/// A story, and the corrected question when it took a correction to find it.
pub type Answered = (Uuid, Option<String>);

/// One way to read the question: its words, and whether the last one is only a beginning.
#[derive(Clone, Debug)]
struct Reading {
    words: Vec<String>,
    open: bool,
}

impl Reading {
    fn text(&self) -> String {
        self.words.join(" ")
    }

    fn query(&self) -> String {
        let end = if self.open { ":*" } else { "" };
        format!("{}{end}", self.words.join(" & "))
    }
}

struct Hit {
    id: Uuid,
    exact_title: bool,
    score: f64,
    reading: String,
}

impl Hit {
    fn order(&self, other: &Self) -> Ordering {
        let title = other.exact_title.cmp(&self.exact_title);
        title.then(other.score.total_cmp(&self.score))
    }
}

fn nine_decimals(value: f64) -> f64 {
    (value * 1e9).round() / 1e9
}

/// Insert, delete, replace or swap two neighbours: exactly one of them, exactly once.
pub fn one_edit(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[same..], &b[same..]);
    let swapped = x.len() > 1 && y.len() > 1 && x[0] == y[1] && x[1] == y[0] && x[2..] == y[2..];
    let replaced = !x.is_empty() && !y.is_empty() && x[1..] == y[1..];
    let deleted = !x.is_empty() && x[1..] == *y;
    let inserted = !y.is_empty() && *x == y[1..];
    a != b && (swapped || replaced || deleted || inserted)
}

pub struct Slow<'a> {
    tales: HashMap<Uuid, &'a Tale>,
    known: BTreeSet<String>,
    most_reads: i64,
}

impl<'a> Slow<'a> {
    /// Writes the documents into a temporary table of this connection.
    pub async fn new(conn: &mut PgConnection, tales: &'a [Tale]) -> Self {
        run(conn, "create temporary table slow (id uuid, doc tsvector)").await;
        let visible: Vec<&Tale> = tales.iter().filter(|tale| tale.visible()).collect();
        let mut known = BTreeSet::new();
        for tale in &visible {
            let mut tags = tale.tags.clone();
            tags.sort_by_key(|(_, name)| slugify(name));
            let tags: Vec<String> = tags.into_iter().map(|(_, name)| name).collect();
            let parts = [&tale.title, &tale.pen_name, &tags.join(" "), &tale.synopsis];
            let parts = parts.map(|part| words(part));
            known.extend(parts[..3].iter().flatten().cloned());
            let [title, pen_name, tags, synopsis] = parts.map(|part| part.join(" "));
            sqlx::query(
                "insert into slow values ($1, setweight(to_tsvector('simple', $2), 'A')
                     || setweight(to_tsvector('simple', $3), 'B')
                     || setweight(to_tsvector('simple', $4), 'C')
                     || setweight(to_tsvector('simple', $5), 'D'))",
            )
            .bind(tale.id)
            .bind(title)
            .bind(pen_name)
            .bind(tags)
            .bind(synopsis)
            .execute(&mut *conn)
            .await
            .expect("a slow document");
        }
        let most_reads = visible.iter().map(|tale| tale.reads).max();
        let tales = visible.into_iter().map(|tale| (tale.id, tale));
        Self {
            most_reads: most_reads.unwrap_or(0),
            tales: tales.collect(),
            known,
        }
    }

    fn popularity(&self, tale: &Tale) -> f64 {
        if self.most_reads == 0 {
            return 0.0;
        }
        nine_decimals((tale.reads as f64).ln_1p() / (self.most_reads as f64).ln_1p())
    }

    /// The stories that one of the readings finds, each once with its best reading.
    async fn hits(
        &self,
        conn: &mut PgConnection,
        readings: &[Reading],
        filter: Filter,
        hours: i64,
    ) -> Vec<Hit> {
        let mut best: HashMap<Uuid, Hit> = HashMap::new();
        for reading in readings {
            let rows: Vec<(Uuid, f64)> = sqlx::query_as(
                "select id, ts_rank_cd(doc, to_tsquery('simple', $1), 32)::float8 from slow
                 where doc @@ to_tsquery('simple', $1)",
            )
            .bind(reading.query())
            .fetch_all(&mut *conn)
            .await
            .expect("slow search");
            for (id, rank) in rows {
                let tale = self.tales[&id];
                if !filter.keeps(tale) {
                    continue;
                }
                let days = (tale.last + hours) as f64 / 24.0;
                let fresh = 0.5_f64.powf(days / 30.0);
                let popular = 1.0 + 0.5 * self.popularity(tale);
                let hit = Hit {
                    id,
                    exact_title: words(&tale.title) == reading.words,
                    score: nine_decimals(rank * popular * (1.0 + 0.2 * fresh)),
                    reading: reading.text(),
                };
                let better = best.get(&id).is_none_or(|old| {
                    let order = hit.order(old).then_with(|| hit.reading.cmp(&old.reading));
                    order == Ordering::Less
                });
                if better {
                    best.insert(id, hit);
                }
            }
        }
        self.candidates(best.into_values().collect(), readings)
    }

    /// The 500 most popular, the 500 most popular whose title begins like the question, and
    /// every exact title.
    fn candidates(&self, mut hits: Vec<Hit>, readings: &[Reading]) -> Vec<Hit> {
        hits.sort_by(|a, b| {
            let of = |hit: &Hit| self.popularity(self.tales[&hit.id]);
            of(b).total_cmp(&of(a)).then(b.id.cmp(&a.id))
        });
        let (mut all, mut begin) = (0, 0);
        hits.retain(|hit| {
            let title = words(&self.tales[&hit.id].title).join(" ");
            let begins = readings.iter().any(|r| title.starts_with(&r.text()));
            all += 1;
            begin += usize::from(begins);
            all <= 500 || (begins && begin <= 500) || hit.exact_title
        });
        hits
    }

    /// The stories in the order of the spec, each with the corrected question that found
    /// it, and the corrected question of the whole answer. `hours` is the time from `NOW`
    /// to the first page.
    pub async fn find(
        &self,
        conn: &mut PgConnection,
        text: &str,
        filter: Filter,
        sort: SortOrder,
        hours: i64,
    ) -> (Vec<Answered>, Option<String>) {
        let asked = Reading {
            words: words(text),
            open: true,
        };
        let one = std::slice::from_ref(&asked);
        let mut right = self.hits(conn, one, filter, hours).await;
        let mut corrected = Vec::new();
        if right.len() < 5 {
            let mut readings = Vec::new();
            for (place, word) in asked.words.iter().enumerate() {
                if word.chars().count() < 3 {
                    continue;
                }
                for known in self.known.iter().filter(|known| one_edit(word, known)) {
                    let mut reading = asked.clone();
                    reading.words[place].clone_from(known);
                    reading.open = place + 1 < asked.words.len();
                    readings.push(reading);
                }
            }
            corrected = self.hits(conn, &readings, filter, hours).await;
            corrected.retain(|hit| !right.iter().any(|found| found.id == hit.id));
        }
        let by_id = |a: &Hit, b: &Hit| b.id.cmp(&a.id);
        corrected.sort_by(|a, b| a.order(b).then(by_id(a, b)));
        let question = corrected.first().map(|hit| hit.reading.clone());
        let order = |a: &Hit, b: &Hit| {
            let (x, y) = (self.tales[&a.id], self.tales[&b.id]);
            let value = match sort {
                SortOrder::Relevance => a.order(b),
                SortOrder::Updated => x.last.cmp(&y.last),
                SortOrder::New => x.first.cmp(&y.first),
                SortOrder::Reads => y.reads.cmp(&x.reads),
                SortOrder::Rating => y.rating.total_cmp(&x.rating),
            };
            value.then(by_id(a, b))
        };
        right.sort_by(order);
        corrected.sort_by(order);
        let right = right.into_iter().map(|hit| (hit.id, None));
        let corrected = corrected.into_iter().map(|hit| (hit.id, Some(hit.reading)));
        (right.chain(corrected).collect(), question)
    }
}
