//! Seed test data (M0-11).

use std::path::Path;
use std::time::Duration;

use kernel::{AppError, BlockDocument, ChapterId, StoryId};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore as _, SeedableRng as _};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

// ---- M0-11 seed -----------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SeedOptions {
    pub stories: usize,
    pub chapters: usize,
    pub words: usize,
    pub seed: u64,
    pub public_origin: String,
    pub force_append: bool,
    /// Where the manifest is written; `-` writes no file (the caller prints it).
    pub manifest_path: std::path::PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedManifestEntry {
    pub slug: String,
    pub weight: f64,
}

#[derive(Debug, Clone)]
pub struct SeedReport {
    pub stories: usize,
    pub chapters: usize,
    pub manifest: Vec<SeedManifestEntry>,
}

impl SeedReport {
    /// The manifest as JSON text: `{"stories": [{"slug": ..., "weight": ...}]}`.
    pub fn manifest_json(&self) -> String {
        format!("{:#}", serde_json::json!({ "stories": self.manifest }))
    }
}

/// Deterministic picker. `ChaCha8` gives the same numbers on every platform
/// and with every Rust version (ALGORITHMS-MATH §15).
struct Rng(ChaCha8Rng);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(ChaCha8Rng::seed_from_u64(seed))
    }
    fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n.max(1)).unwrap_or(1);
        usize::try_from(self.0.next_u64() % n).unwrap_or(0)
    }
}

const SYLLABLES: &str = include_str!("../../data/vi_syllables.txt");

static SYLLABLE_LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

/// Only a test site may be seeded: this machine, or a host whose first label is
/// `test` or starts with `test-`. An address that cannot be parsed is refused.
fn origin_allowed(origin: &str) -> bool {
    let Ok(uri) = origin.parse::<axum::http::Uri>() else {
        return false;
    };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    let first_label = host.split('.').next().unwrap_or_default();
    host == "localhost"
        || host == "127.0.0.1"
        || first_label == "test"
        || first_label.starts_with("test-")
}

async fn refuse_non_empty(conn: &mut sqlx::PgConnection) -> Result<(), AppError> {
    let existing: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(conn)
        .await
        .map_err(db_err)?;
    if existing > 0 {
        return Err(AppError::conflict("catalog.seed_non_empty"));
    }
    Ok(())
}

/// Proves that the manifest can be written, and keeps the content of an older one.
fn open_manifest(path: &Path) -> Result<(), AppError> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map(drop)
        .map_err(|e| manifest_err(path, e))
}

fn manifest_err(path: &Path, e: std::io::Error) -> AppError {
    let source = anyhow::Error::from(e);
    AppError::internal(source.context(format!("cannot write the manifest {}", path.display())))
}

async fn insert_chapters(
    conn: &mut sqlx::PgConnection,
    opts: &SeedOptions,
    syllables: &'static [&'static str],
    rng: &mut Rng,
    story_id: StoryId,
    author: Uuid,
    base_time: time::OffsetDateTime,
) -> Result<(), AppError> {
    let pick = |rng: &mut Rng| syllables[rng.below(syllables.len())];
    // Chapters in chunks of 1,000.
    let all_numbers: Vec<usize> = (1..=opts.chapters).collect();
    for chunk_numbers in all_numbers.chunks(1_000) {
        let chunk = chunk_numbers.len();
        let mut chapter_ids = Vec::with_capacity(chunk);
        let mut story_ids = Vec::with_capacity(chunk);
        let mut numbers = Vec::with_capacity(chunk);
        let mut titles = Vec::with_capacity(chunk);
        let mut published = Vec::with_capacity(chunk);
        let mut revision_ids = Vec::with_capacity(chunk);
        let mut word_counts = Vec::with_capacity(chunk);
        let mut contents = Vec::with_capacity(chunk);
        for &number in chunk_numbers {
            let text = (0..opts.words)
                .map(|_| pick(rng))
                .collect::<Vec<_>>()
                .join(" ");
            let mut counter = 0_u64;
            let doc = BlockDocument::from_plain_text(&text, || {
                counter += 1;
                kernel::ParagraphId::new(format!("p{counter}"))
            });
            chapter_ids.push(ChapterId::new().as_uuid());
            story_ids.push(story_id.as_uuid());
            numbers.push(i32::try_from(number).unwrap_or(0));
            titles.push(format!("Chương {number}"));
            published.push(base_time + Duration::from_hours(u64::try_from(number).unwrap_or(0)));
            revision_ids.push(kernel::RevisionId::new().as_uuid());
            word_counts.push(i32::try_from(doc.word_count()).unwrap_or(0));
            contents.push(serde_json::to_value(&doc).map_err(|e| AppError::internal(e.into()))?);
        }
        sqlx::query(
            "insert into catalog.chapters \
     (id, story_id, number, title, state, published_at, \
      current_revision_id, word_count) \
     select id, story_id, number, title, 'published', published_at, \
            revision_id, word_count \
     from unnest($1::uuid[], $2::uuid[], $3::int[], $4::text[], \
                 $5::timestamptz[], $6::uuid[], $7::int[]) \
          as t(id, story_id, number, title, published_at, revision_id, word_count)",
        )
        .bind(&chapter_ids)
        .bind(&story_ids)
        .bind(&numbers)
        .bind(&titles)
        .bind(&published)
        .bind(&revision_ids)
        .bind(&word_counts)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        let created_by: Vec<Uuid> = vec![author; chunk];
        let revision_nos: Vec<i32> = vec![1; chunk];
        sqlx::query(
            "insert into catalog.chapter_revisions \
     (id, chapter_id, revision_no, content, word_count, created_by) \
     select * from unnest($1::uuid[], $2::uuid[], $3::int[], \
                          $4::jsonb[], $5::int[], $6::uuid[])",
        )
        .bind(&revision_ids)
        .bind(&chapter_ids)
        .bind(&revision_nos)
        .bind(&contents)
        .bind(&word_counts)
        .bind(&created_by)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    }

    Ok(())
}
async fn insert_authors(
    conn: &mut sqlx::PgConnection,
    syllables: &'static [&'static str],
    rng: &mut Rng,
) -> Result<Vec<Uuid>, AppError> {
    let pick = |rng: &mut Rng| syllables[rng.below(syllables.len())];
    // 50 fake authors, deterministic pen names.
    let mut author_ids = Vec::new();
    for i in 0..50 {
        let id = Uuid::now_v7();
        let pen = format!("Tác Giả {} {}", pick(rng), i);
        sqlx::query(
            "insert into catalog.author_profiles (user_id, pen_name) values ($1, $2) \
     on conflict (pen_name) do nothing",
        )
        .bind(id)
        .bind(&pen)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
        let actual: Uuid = sqlx::query_scalar(
            "select user_id from catalog.author_profiles where pen_name = $1::citext",
        )
        .bind(&pen)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
        author_ids.push(actual);
    }

    Ok(author_ids)
}
async fn seed_tx(
    conn: &mut sqlx::PgConnection,
    opts: &SeedOptions,
    syllables: &'static [&'static str],
    rng: &mut Rng,
) -> Result<SeedReport, AppError> {
    let pick = |rng: &mut Rng| syllables[rng.below(syllables.len())];
    let author_ids = insert_authors(conn, syllables, rng).await?;

    let mut used_slugs: std::collections::HashSet<String> =
        sqlx::query_scalar("select slug::text from catalog.stories")
            .fetch_all(&mut *conn)
            .await
            .map_err(db_err)?
            .into_iter()
            .collect();
    let mut manifest = Vec::new();
    let harmonic: f64 = (1..=opts.stories)
        .map(|k| f64::from(u32::try_from(k).unwrap_or(u32::MAX)).powf(-1.1))
        .sum();
    let base_time = time::OffsetDateTime::from_unix_timestamp(1_700_000_000)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);

    for story_index in 0..opts.stories {
        let title_words = 2 + rng.below(5);
        let title = (0..title_words)
            .map(|_| pick(rng))
            .collect::<Vec<_>>()
            .join(" ");
        let title = {
            let mut chars = title.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => title,
            }
        };
        let mut slug = kernel::slugify(&title);
        if slug.is_empty() {
            slug = format!("truyen-{}", story_index + 1);
        }
        if used_slugs.contains(&slug) {
            let base_slug = slug.clone();
            slug = (2..=used_slugs.len() + 2)
                .map(|suffix| format!("{base_slug}-{suffix}"))
                .find(|candidate| !used_slugs.contains(candidate))
                .unwrap_or(base_slug);
        }
        used_slugs.insert(slug.clone());
        let story_id = StoryId::new();
        let author = author_ids[story_index % author_ids.len()];
        let progress = ["ongoing", "completed", "hiatus"][rng.below(3)];
        let synopsis = (0..30).map(|_| pick(rng)).collect::<Vec<_>>().join(" ");
        let chapter_words = opts.words;
        sqlx::query(
            "insert into catalog.stories \
         (id, slug, author_id, title, synopsis, review_state, progress, \
          published_chapter_count, word_count, first_published_at, last_chapter_at) \
         values ($1,$2,$3,$4,$5,'approved',$6::catalog.story_progress,$7,$8,$9,$10)",
        )
        .bind(story_id.as_uuid())
        .bind(&slug)
        .bind(author)
        .bind(&title)
        .bind(&synopsis)
        .bind(progress)
        .bind(i32::try_from(opts.chapters).unwrap_or(0))
        .bind(i64::try_from(opts.chapters * chapter_words).unwrap_or(0))
        .bind(base_time)
        .bind(base_time + Duration::from_hours(u64::try_from(opts.chapters).unwrap_or(0)))
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;

        insert_chapters(conn, opts, syllables, rng, story_id, author, base_time).await?;

        let rank = story_index + 1;
        manifest.push(SeedManifestEntry {
            slug,
            weight: f64::from(u32::try_from(rank).unwrap_or(u32::MAX)).powf(-1.1) / harmonic,
        });
    }
    Ok(SeedReport {
        stories: opts.stories,
        chapters: opts.stories * opts.chapters,
        manifest,
    })
}

pub async fn seed_test_data(db: &platform::Db, opts: &SeedOptions) -> Result<SeedReport, AppError> {
    if !origin_allowed(&opts.public_origin) {
        return Err(AppError::forbidden("catalog.seed_refused_origin"));
    }
    let syllables: &'static [&'static str] =
        SYLLABLE_LIST.get_or_init(|| SYLLABLES.lines().filter(|l| !l.is_empty()).collect());
    let mut rng = Rng::new(opts.seed);
    let opts = opts.clone();
    // The manifest is opened before the first row and written before the commit,
    // so there is never seeded data without its manifest.
    platform::with_tx(db, |conn| {
        Box::pin(async move {
            if !opts.force_append {
                refuse_non_empty(conn).await?;
            }
            let path = opts.manifest_path.as_path();
            let to_file = path != Path::new("-");
            if to_file {
                open_manifest(path)?;
            }
            let report = seed_tx(conn, &opts, syllables, &mut rng).await?;
            if to_file {
                std::fs::write(path, report.manifest_json()).map_err(|e| manifest_err(path, e))?;
            }
            Ok(report)
        })
    })
    .await
}
