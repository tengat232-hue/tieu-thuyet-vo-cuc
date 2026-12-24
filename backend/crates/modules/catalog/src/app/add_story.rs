//! A new story together with its first chapter (M0-34, `vocuc add-story`).

use std::collections::BTreeMap;

use kernel::{AppError, BlockDocument, Ctx, StoryId, UserId, char_len_between, slugify};
use platform::Registry;
use sqlx::PgConnection;
use unicode_normalization::UnicodeNormalization as _;
use uuid::Uuid;

use crate::api::{ChapterRef, StoryRef, append_chapter, db_err};

#[derive(Debug, Clone)]
pub struct NewStory {
    /// `None`: made from the title.
    pub slug: Option<String>,
    pub title: String,
    pub pen_name: String,
    pub synopsis: String,
}

#[derive(Debug, Clone)]
pub struct AddedStory {
    pub story: StoryRef,
    pub chapter: ChapterRef,
    pub event_id: Uuid,
}

/// The texts as they are stored.
struct CleanTexts {
    slug: String,
    title: String,
    pen_name: String,
    synopsis: String,
    chapter_title: String,
}

/// NFC on one line: runs of white space become one space, the ends are trimmed.
fn one_line(text: &str) -> String {
    let nfc: String = text.nfc().collect();
    nfc.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_line(text: &str, min: usize, max: usize) -> bool {
    char_len_between(text, min, max) && !text.chars().any(char::is_control)
}

fn is_synopsis(text: &str) -> bool {
    char_len_between(text, 0, 3_000) && !text.chars().any(|c| c.is_control() && c != '\n')
}

/// `^[a-z0-9]+(-[a-z0-9]+)*$`, 1 to 80 characters.
fn is_slug(slug: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    slug.len() <= 80 && slug.split('-').all(is_part)
}

fn clean(story: NewStory, chapter_title: &str) -> Result<CleanTexts, AppError> {
    let title = one_line(&story.title);
    let texts = CleanTexts {
        slug: story.slug.unwrap_or_else(|| slugify(&title)),
        title,
        pen_name: one_line(&story.pen_name),
        synopsis: story.synopsis.nfc().collect::<String>().trim().to_owned(),
        chapter_title: one_line(chapter_title),
    };
    let checks = [
        (
            "title",
            is_line(&texts.title, 2, 120),
            "must have 2 to 120 characters and no control characters",
        ),
        (
            "penName",
            is_line(&texts.pen_name, 1, 80),
            "must have 1 to 80 characters and no control characters",
        ),
        (
            "chapterTitle",
            is_line(&texts.chapter_title, 1, 150),
            "must have 1 to 150 characters and no control characters",
        ),
        (
            "synopsis",
            is_synopsis(&texts.synopsis),
            "must have at most 3000 characters and no control characters except line breaks",
        ),
        (
            "slug",
            is_slug(&texts.slug),
            "must have 1 to 80 characters, a-z and 0-9 with single hyphens between them; \
             a title without such letters needs a slug of its own",
        ),
    ];
    let broken: BTreeMap<String, &'static str> = checks
        .into_iter()
        .filter(|(_, valid, _)| !valid)
        .map(|(field, _, rule)| (field.to_owned(), rule))
        .collect();
    if broken.is_empty() {
        Ok(texts)
    } else {
        Err(AppError::invalid("catalog.invalid_story", broken))
    }
}

/// The author with this pen name (compared without case), created when there is none.
async fn author_for(
    conn: &mut PgConnection,
    ctx: &Ctx,
    pen_name: &str,
) -> Result<UserId, AppError> {
    // Waits for another transaction that adds the same name; the next statement then sees it.
    sqlx::query(
        "insert into catalog.author_profiles (user_id, pen_name, created_at) \
         values ($1, $2, $3) on conflict (pen_name) do nothing",
    )
    .bind(UserId::new().as_uuid())
    .bind(pen_name)
    .bind(ctx.now.as_offset())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let id: Uuid = sqlx::query_scalar(
        "select user_id from catalog.author_profiles where pen_name = $1::citext",
    )
    .bind(pen_name)
    .fetch_one(conn)
    .await
    .map_err(db_err)?;
    Ok(UserId::from_uuid(id))
}

/// Add an approved story and publish its first chapter in the caller's transaction.
///
/// After an error the caller has to roll back, as `platform::with_tx` does.
///
/// # Errors
/// 422 `catalog.invalid_story` with every broken field, 422 `content.invalid`,
/// 409 `catalog.slug_taken`, or an internal error.
pub async fn add_story(
    conn: &mut PgConnection,
    ctx: &Ctx,
    registry: &Registry,
    story: NewStory,
    chapter_title: &str,
    content: BlockDocument,
) -> Result<AddedStory, AppError> {
    let texts = clean(story, chapter_title)?;
    content.validate()?;
    // Every call takes the pen name first and the slug second, so two calls cannot deadlock.
    let author_id = author_for(conn, ctx, &texts.pen_name).await?;
    let id = StoryId::new();
    // No chapter is counted yet: `append_chapter` does that, as for every later chapter.
    let inserted = sqlx::query(
        "insert into catalog.stories \
         (id, slug, author_id, title, synopsis, review_state, first_published_at, created_at) \
         values ($1, $2, $3, $4, $5, 'approved', $6, $6) on conflict (slug) do nothing",
    )
    .bind(id.as_uuid())
    .bind(&texts.slug)
    .bind(author_id.as_uuid())
    .bind(&texts.title)
    .bind(&texts.synopsis)
    .bind(ctx.now.as_offset())
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    if inserted.rows_affected() == 0 {
        return Err(AppError::conflict("catalog.slug_taken"));
    }
    let (chapter, event_id) = append_chapter(
        conn,
        ctx,
        registry,
        id,
        author_id,
        &texts.chapter_title,
        &content,
    )
    .await?;
    Ok(AddedStory {
        story: StoryRef {
            id,
            slug: texts.slug,
            title: texts.title,
            author_id,
            visible: true,
        },
        chapter,
        event_id,
    })
}
