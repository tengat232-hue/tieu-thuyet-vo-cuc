//! Synthetic deterministic test-data seeder (M0-11 verify stub, DO NOT MERGE).

use std::collections::BTreeMap;
use std::path::PathBuf;

use kernel::{
    AppError, BlockDocument, ChapterId, ParagraphId, RevisionId, StoryId, Timestamp, UserId,
    slugify,
};
use platform::Db;
use serde::{Deserialize, Serialize};
use url::Url;

const SYLLABLES: &str = include_str!("../../data/vi_syllables.txt");

#[derive(Debug, Clone)]
pub struct SeedOptions {
    pub stories: usize,
    pub chapters: usize,
    pub words: usize,
    pub seed: u64,
    pub public_origin: String,
    pub force_append: bool,
    pub manifest_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedManifestEntry {
    pub slug: String,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedReport {
    pub stories: usize,
    pub chapters: usize,
    pub manifest: Vec<SeedManifestEntry>,
}

struct Rng {
    seed: u64,
    step: u64,
}

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hasher::write_u64(&mut hasher, self.seed);
        std::hash::Hasher::write_u64(&mut hasher, self.step);
        self.step = self.step.wrapping_add(1);
        std::hash::Hasher::finish(&hasher)
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        let len = u64::try_from(items.len()).unwrap_or(1);
        let idx = usize::try_from(self.next_u64() % len).unwrap_or(0);
        items[idx]
    }
}

fn db_err(e: sqlx::Error) -> AppError {
    AppError::internal(anyhow::Error::from(e))
}

fn check_origin(origin: &str) -> Result<(), AppError> {
    let parsed = Url::parse(origin).map_err(|_| {
        AppError::invalid(
            "catalog.bad_origin",
            BTreeMap::from([("origin".to_owned(), "invalid")]),
        )
    })?;
    let host = parsed.host_str().unwrap_or("");
    let allowed = host == "localhost" || host == "127.0.0.1" || host.contains("duckdns.org");
    if !allowed {
        return Err(AppError::forbidden("catalog.seed_refused_origin"));
    }
    Ok(())
}

fn zipf_weights(count: usize) -> Vec<f64> {
    let raw: Vec<f64> = (1..=count)
        .map(|i| {
            let rank = f64::from(u32::try_from(i).unwrap_or(u32::MAX));
            1.0 / rank.powf(1.1)
        })
        .collect();
    let total: f64 = raw.iter().sum();
    raw.into_iter().map(|w| w / total).collect()
}

async fn insert_chapter(
    conn: &mut sqlx::PgConnection,
    story_id: StoryId,
    author: UserId,
    ch_idx: usize,
    text: &str,
    now: time::OffsetDateTime,
) -> Result<i64, AppError> {
    let ch_id = ChapterId::new();
    let rev_id = RevisionId::new();
    let doc = BlockDocument::from_plain_text(text, || ParagraphId::new("p1"));
    let w = i32::try_from(doc.word_count()).unwrap_or(i32::MAX);
    let content =
        serde_json::to_value(&doc).map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    sqlx::query(
        "insert into catalog.chapters \
         (id, story_id, number, draft_order, title, state, published_at, word_count) \
         values ($1, $2, $3, $3, $4, 'published', $5, $6)",
    )
    .bind(ch_id.as_uuid())
    .bind(story_id.as_uuid())
    .bind(i32::try_from(ch_idx).unwrap_or(i32::MAX))
    .bind(format!("Chương {ch_idx}"))
    .bind(now)
    .bind(w)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "insert into catalog.chapter_revisions \
         (id, chapter_id, revision_no, content, word_count, created_by) \
         values ($1, $2, 1, $3, $4, $5)",
    )
    .bind(rev_id.as_uuid())
    .bind(ch_id.as_uuid())
    .bind(&content)
    .bind(w)
    .bind(author.as_uuid())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query("update catalog.chapters set current_revision_id = $2 where id = $1")
        .bind(ch_id.as_uuid())
        .bind(rev_id.as_uuid())
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(i64::from(w))
}

pub async fn seed_test_data(db: &Db, opts: &SeedOptions) -> Result<SeedReport, AppError> {
    check_origin(&opts.public_origin)?;
    let mut conn = db.pool().acquire().await.map_err(db_err)?;
    let existing: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    if existing > 0 && !opts.force_append {
        return Err(AppError::conflict("catalog.seed_non_empty"));
    }

    let vocab: Vec<&str> = SYLLABLES
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut rng = Rng {
        seed: opts.seed,
        step: 0,
    };
    let weights = zipf_weights(opts.stories);
    let author = UserId::new();
    let suffix = opts.seed;
    let pen = format!("tac-gia-seed-{suffix}-{existing}");
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name) values ($1, $2)")
        .bind(author.as_uuid())
        .bind(&pen)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;

    let now = Timestamp::now().as_offset();
    let mut manifest = Vec::with_capacity(opts.stories);
    let mut total_chapters = 0_usize;
    for (idx, weight) in weights.iter().enumerate() {
        let story_id = StoryId::new();
        let title_words: Vec<&str> = (0..4).map(|_| rng.pick(&vocab)).collect();
        let title = title_words.join(" ");
        let base_slug = slugify(&title);
        let slug = format!("{base_slug}-{suffix}-{existing}-{}", idx + 1);
        let mut story_words = 0_i64;
        sqlx::query(
            "insert into catalog.stories \
             (id, slug, author_id, title, review_state, published_chapter_count, \
              word_count, first_published_at, last_chapter_at) \
             values ($1, $2, $3, $4, 'approved', $5, 0, $6, $6)",
        )
        .bind(story_id.as_uuid())
        .bind(&slug)
        .bind(author.as_uuid())
        .bind(&title)
        .bind(i32::try_from(opts.chapters).unwrap_or(i32::MAX))
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;

        for ch_idx in 1..=opts.chapters {
            let body: Vec<&str> = (0..opts.words).map(|_| rng.pick(&vocab)).collect();
            let text = body.join(" ");
            story_words += insert_chapter(&mut conn, story_id, author, ch_idx, &text, now).await?;
            total_chapters += 1;
        }
        sqlx::query("update catalog.stories set word_count = $2 where id = $1")
            .bind(story_id.as_uuid())
            .bind(story_words)
            .execute(&mut *conn)
            .await
            .map_err(db_err)?;
        manifest.push(SeedManifestEntry {
            slug,
            weight: *weight,
        });
    }

    let payload = serde_json::json!({ "stories": manifest });
    let encoded = serde_json::to_string_pretty(&payload)
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    std::fs::write(&opts.manifest_path, encoded)
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    Ok(SeedReport {
        stories: opts.stories,
        chapters: total_chapters,
        manifest,
    })
}
