//! Release 0.9 demo data: `vocuc seed-demo` fills an EMPTY database with
//! invented sample stories and three users. Passwords come from the
//! environment (`VOCUC_DEMO_READER_PASSWORD`, `VOCUC_DEMO_AUTHOR_PASSWORD`,
//! `VOCUC_DEMO_ADMIN_PASSWORD`) and are stored only as Argon2 hashes.

use anyhow::{Context as _, bail};
use argon2::Argon2;
use argon2::password_hash::{PasswordHasher as _, SaltString};
use kernel::{BlockDocument, ParagraphId};
use platform::{Config, Db};
use uuid::Uuid;

// (title, slug, genre, chapters, cover colour)
const STORIES: &[(&str, &str, &str, i32, &str)] = &[
    (
        "Kiếm Lai Cửu Thiên",
        "kiem-lai-cuu-thien",
        "Tiên hiệp",
        20,
        "#0B5A68",
    ),
    (
        "Đế Vương Hồi Sinh",
        "de-vuong-hoi-sinh",
        "Huyền huyễn",
        18,
        "#7A2E2E",
    ),
    (
        "Thần Y Xuống Núi",
        "than-y-xuong-nui",
        "Đô thị",
        15,
        "#2E6B4F",
    ),
    (
        "Ma Tôn Trọng Sinh",
        "ma-ton-trong-sinh",
        "Tiên hiệp",
        16,
        "#3B2E5A",
    ),
    (
        "Tổng Tài Bá Đạo",
        "tong-tai-ba-dao",
        "Ngôn tình",
        12,
        "#8A4B6B",
    ),
    (
        "Chiến Thần Vô Song",
        "chien-than-vo-song",
        "Quân sự",
        14,
        "#5A4A2E",
    ),
    (
        "Hệ Thống Vô Địch",
        "he-thong-vo-dich",
        "Hệ thống",
        20,
        "#24507A",
    ),
    (
        "Vô Cực Kiếm Tôn",
        "vo-cuc-kiem-ton",
        "Kiếm hiệp",
        17,
        "#0B2230",
    ),
    (
        "Sông Dài Bến Vắng",
        "song-dai-ben-vang",
        "Đời thường",
        8,
        "#6B7A4F",
    ),
    (
        "Phố Nhỏ Mùa Mưa",
        "pho-nho-mua-mua",
        "Ngôn tình",
        10,
        "#4F6B7A",
    ),
    (
        "Đêm Trên Đỉnh Núi",
        "dem-tren-dinh-nui",
        "Kinh dị",
        6,
        "#222222",
    ),
    (
        "Hành Trình Về Đông",
        "hanh-trinh-ve-dong",
        "Phiêu lưu",
        5,
        "#A05A2C",
    ),
];

fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
    Ok(Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("hash password: {e}"))?
        .to_string())
}

fn env_password(name: &str) -> anyhow::Result<String> {
    match std::env::var(name) {
        Ok(v) if !v.is_empty() => Ok(v),
        _ => bail!("{name} is not set; demo passwords come from the environment"),
    }
}

fn cover_svg(title: &str, colour: &str) -> String {
    // Title is invented sample data from STORIES above, never user input.
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='400' height='600'>\
         <rect width='400' height='600' fill='{colour}'/>\
         <text x='200' y='290' fill='#F3EFE6' font-size='34' text-anchor='middle' \
         font-family='serif'>{title}</text>\
         <text x='200' y='340' fill='#B98A2E' font-size='20' text-anchor='middle'>∞</text></svg>"
    )
}

fn chapter_text(title: &str, number: i32) -> String {
    format!(
        "Gió sớm thổi qua mái hiên, mang theo mùi đất ẩm sau cơn mưa đêm. \
         Nhân vật chính của {title} đứng lặng hồi lâu, nhìn con đường phía trước \
         còn phủ sương mỏng.\n\n\
         Chương {number} bắt đầu bằng một quyết định tưởng như nhỏ bé, nhưng \
         lại đổi hướng cả hành trình. Người bạn đồng hành hỏi khẽ: \"Đi tiếp \
         chứ?\" Câu trả lời chỉ là một cái gật đầu.\n\n\
         Họ bước đi khi mặt trời vừa nhô khỏi rặng núi. Phía sau là những gì \
         đã qua, phía trước là điều chưa ai biết trước. Và câu chuyện, như mọi \
         câu chuyện hay, chỉ mới thật sự bắt đầu."
    )
}

pub async fn seed_demo() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let db = Db::connect(&config).await?;
    let pool = db.pool();

    let existing: i64 = sqlx::query_scalar("select count(*) from catalog.stories")
        .fetch_one(pool)
        .await
        .context("count stories (did you run `vocuc migrate` first?)")?;
    if existing > 0 {
        bail!("refusing to seed demo data: database already has {existing} stories");
    }

    let users = [
        (
            "docgia",
            "Độc Giả Mẫu",
            "reader",
            env_password("VOCUC_DEMO_READER_PASSWORD")?,
        ),
        (
            "tacgia",
            "Tác Giả Mẫu",
            "author",
            env_password("VOCUC_DEMO_AUTHOR_PASSWORD")?,
        ),
        (
            "quantri",
            "Quản Trị Mẫu",
            "admin",
            env_password("VOCUC_DEMO_ADMIN_PASSWORD")?,
        ),
    ];
    let mut author_id = Uuid::nil();
    for (handle, name, role, password) in &users {
        let id = Uuid::now_v7();
        if *role == "author" {
            author_id = id;
        }
        sqlx::query(
            "insert into identity.users (id, handle, email, email_verified_at, display_name, status) \
             values ($1, $2, $3, now(), $4, 'active')",
        )
        .bind(id)
        .bind(handle)
        .bind(format!("{handle}@demo.invalid"))
        .bind(name)
        .execute(pool)
        .await?;
        sqlx::query("insert into identity.credentials (user_id, password_hash) values ($1, $2)")
            .bind(id)
            .bind(hash_password(password)?)
            .execute(pool)
            .await?;
        sqlx::query(
            "insert into identity.user_roles (user_id, role_id) \
             select $1, id from identity.roles where key = $2",
        )
        .bind(id)
        .bind(role)
        .execute(pool)
        .await?;
    }
    sqlx::query("insert into catalog.author_profiles (user_id, pen_name, bio) values ($1, $2, $3)")
        .bind(author_id)
        .bind("Tác Giả Mẫu")
        .bind("Tác giả của dữ liệu mẫu bản demo 0.9.")
        .execute(pool)
        .await?;

    let total_chapters = seed_stories(pool, author_id).await?;
    println!(
        "seeded demo data: {} stories, {total_chapters} chapters, 3 users (docgia/tacgia/quantri)",
        STORIES.len()
    );
    Ok(())
}

async fn seed_stories(pool: &sqlx::PgPool, author_id: Uuid) -> anyhow::Result<i32> {
    let mut total_chapters = 0;
    for (title, slug, genre, chapters, colour) in STORIES {
        let story_id = Uuid::now_v7();
        let cover_id = Uuid::now_v7();
        let svg = cover_svg(title, colour);
        let mut sha = [0u8; 32];
        sha[..16].copy_from_slice(cover_id.as_bytes());
        sha[16..].copy_from_slice(story_id.as_bytes());
        sqlx::query(
            "insert into media.media (id, owner_id, purpose, state, sha256, variants, bytes, width, height) \
             values ($1, $2, 'cover', 'ready', $3, $4, $5, 400, 600)",
        )
        .bind(cover_id)
        .bind(author_id)
        .bind(&sha[..])
        .bind(serde_json::json!({ "cover_svg": svg }))
        .bind(i64::try_from(svg.len()).unwrap_or(i64::MAX))
        .execute(pool)
        .await?;
        sqlx::query(
            "insert into catalog.stories (id, slug, author_id, title, synopsis, cover_media_id, \
             review_state, progress, published_chapter_count, word_count, first_published_at, last_chapter_at) \
             values ($1, $2, $3, $4, $5, $6, 'approved', 'ongoing', $7, $8, now(), now())",
        )
        .bind(story_id)
        .bind(slug)
        .bind(author_id)
        .bind(title)
        .bind(format!("[{genre}] Truyện mẫu bịa cho bản demo 0.9: {title}."))
        .bind(cover_id)
        .bind(chapters)
        .bind(i64::from(*chapters) * 120)
        .execute(pool)
        .await?;

        for number in 1..=*chapters {
            let chapter_id = Uuid::now_v7();
            let revision_id = Uuid::now_v7();
            let text = chapter_text(title, number);
            let mut n = 0;
            let doc = BlockDocument::from_plain_text(&text, || {
                n += 1;
                ParagraphId::new(format!("p{n}"))
            });
            let words = i32::try_from(doc.word_count()).unwrap_or(i32::MAX);
            sqlx::query(
                "insert into catalog.chapters (id, story_id, number, title, state, published_at, current_revision_id, word_count) \
                 values ($1, $2, $3, $4, 'published', now(), $5, $6)",
            )
            .bind(chapter_id)
            .bind(story_id)
            .bind(number)
            .bind(format!("Chương {number}: Khởi đầu mới"))
            .bind(revision_id)
            .bind(words)
            .execute(pool)
            .await?;
            sqlx::query(
                "insert into catalog.chapter_revisions (id, chapter_id, revision_no, content, word_count, created_by) \
                 values ($1, $2, 1, $3, $4, $5)",
            )
            .bind(revision_id)
            .bind(chapter_id)
            .bind(serde_json::to_value(&doc)?)
            .bind(words)
            .bind(author_id)
            .execute(pool)
            .await?;
            total_chapters += 1;
        }
    }
    Ok(total_chapters)
}
