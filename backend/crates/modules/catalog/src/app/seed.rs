//! Seed test data (M0-11).

use std::time::Duration;

use kernel::{AppError, BlockDocument, ChapterId, StoryId};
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

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*: deterministic across platforms.
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n.max(1)).unwrap_or(1)).unwrap_or(0)
    }
}

const SYLLABLES: &str = include_str!("../../data/vi_syllables.txt");

static SYLLABLE_LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();

fn origin_allowed(origin: &str) -> bool {
    let host = origin
        .split("://")
        .nth(1)
        .unwrap_or(origin)
        .split(['/', ':', '?', '#'])
        .next()
        .unwrap_or("");
    host == "localhost" || host == "127.0.0.1" || host.contains("duckdns.org")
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
    let mut done = 0;
    while done < opts.chapters {
        let chunk = (opts.chapters - done).min(1_000);
        let mut chapter_ids = Vec::with_capacity(chunk);
        let mut story_ids = Vec::with_capacity(chunk);
        let mut numbers = Vec::with_capacity(chunk);
        let mut titles = Vec::with_capacity(chunk);
        let mut published = Vec::with_capacity(chunk);
        let mut revision_ids = Vec::with_capacity(chunk);
        let mut word_counts = Vec::with_capacity(chunk);
        let mut contents = Vec::with_capacity(chunk);
        for j in 0..chunk {
            let number = done + j + 1;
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
        done += chunk;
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
    if !opts.force_append {
        let existing: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
            .fetch_one(&mut *conn)
            .await
            .map_err(db_err)?;
        if existing > 0 {
            return Err(AppError::conflict("catalog.seed_non_empty"));
        }
    }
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
        let base_slug = slug.clone();
        let mut suffix = 2;
        while !used_slugs.insert(slug.clone()) {
            slug = format!("{base_slug}-{suffix}");
            suffix += 1;
        }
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
    let mut rng = Rng(opts.seed | 1);
    let manifest_path = opts.manifest_path.clone();
    let opts = opts.clone();
    let report = platform::with_tx(db, |conn| {
        Box::pin(async move { seed_tx(conn, &opts, syllables, &mut rng).await })
    })
    .await?;

    let manifest_json = serde_json::json!({ "stories": report.manifest });
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest_json).map_err(|e| AppError::internal(e.into()))?,
    )
    .map_err(|e| AppError::internal(e.into()))?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::{Rng, origin_allowed};

    #[test]
    fn rng_sequence_is_pinned() {
        let mut rng = Rng(43);
        let seq: Vec<u64> = (0..5).map(|_| rng.next()).collect();
        let mut again = Rng(43);
        let seq2: Vec<u64> = (0..5).map(|_| again.next()).collect();
        assert_eq!(seq, seq2);
        assert_ne!(seq[0], seq[1]);
        assert!(seq.iter().all(|v| *v != 0));
        // Pinned first value: any operator change in next() breaks this.
        assert_eq!(seq[0], 11_435_511_379_416_088_765);
        assert_eq!(Rng(123_456_789).next(), 17_131_907_776_045_769_687);
        let mut other = Rng(44);
        assert_ne!(other.next(), seq[0]);
    }

    #[test]
    fn rng_below_bounds() {
        let mut rng = Rng(7);
        for _ in 0..100 {
            assert!(rng.below(10) < 10);
        }
        assert_eq!(rng.below(1), 0);
    }

    #[test]
    fn origin_rules() {
        assert!(origin_allowed("http://localhost:3000"));
        assert!(origin_allowed("http://127.0.0.1:8080"));
        assert!(origin_allowed("https://thuvienvocuc.duckdns.org"));
        assert!(!origin_allowed("https://example.com"));
        assert!(!origin_allowed("https://notlocalhost.com"));
    }
}
