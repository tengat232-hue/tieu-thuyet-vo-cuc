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
        "Thanh Kiếm Gỗ Của Cha",
        "thanh-kiem-go-cua-cha",
        "Tiên hiệp",
        20,
        "#0B5A68",
    ),
    (
        "Ngai Vàng Lần Thứ Hai",
        "ngai-vang-lan-thu-hai",
        "Huyền huyễn",
        18,
        "#7A2E2E",
    ),
    (
        "Hộp Kim Châm Xuống Phố",
        "hop-kim-cham-xuong-pho",
        "Đô thị",
        15,
        "#2E6B4F",
    ),
    (
        "Ba Trăm Năm Sau Lời Hứa",
        "ba-tram-nam-sau-loi-hua",
        "Tiên hiệp",
        16,
        "#3B2E5A",
    ),
    (
        "Hợp Đồng Cà Phê Ít Đường",
        "hop-dong-ca-phe-it-duong",
        "Ngôn tình",
        12,
        "#8A4B6B",
    ),
    (
        "Người Trở Về Sau Mười Năm",
        "nguoi-tro-ve-sau-muoi-nam",
        "Quân sự",
        14,
        "#5A4A2E",
    ),
    (
        "Nhiệm Vụ Mỗi Buổi Sáng",
        "nhiem-vu-moi-buoi-sang",
        "Hệ thống",
        20,
        "#24507A",
    ),
    (
        "Vòng Xoay Trên Cổ Tay",
        "vong-xoay-tren-co-tay",
        "Kiếm hiệp",
        17,
        "#0B2230",
    ),
    (
        "Quán Nước Bên Bến Sông",
        "quan-nuoc-ben-ben-song",
        "Đời thường",
        8,
        "#6B7A4F",
    ),
    (
        "Chiếc Ô Mùa Mưa",
        "chiec-o-mua-mua",
        "Ngôn tình",
        10,
        "#4F6B7A",
    ),
    (
        "Tiếng Gõ Cửa Lúc Ba Giờ",
        "tieng-go-cua-luc-ba-gio",
        "Kinh dị",
        6,
        "#222222",
    ),
    (
        "Bản Đồ Vẽ Tay Của Ông",
        "ban-do-ve-tay-cua-ong",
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

/// First 3 chapters written out for 4 stories (owner addendum); the frontend
/// sample data in `frontend/src/demo/data.ts` carries the same text.
/// (slug, chapter number, title, paragraphs joined by blank lines)
const SPECIAL_CHAPTERS: &[(&str, i32, &str, &str)] = &[
    (
        "vong-xoay-tren-co-tay",
        1,
        "Cánh cổng khép lại",
        "Đêm mưa ấy, Lâm Phong đứng dưới chân núi Thanh Vân, nhìn cánh cổng tông môn khép lại sau lưng. Mười năm tu luyện, đổi lại một câu “phế vật” và thanh kiếm gãy bị ném xuống vực sâu.

Hắn không khóc. Cổ tay trái, nơi vòng xoáy khắc sâu vào da thịt từ ngày sinh ra, bỗng nóng lên như có một sợi chỉ vàng đang chảy trong huyết mạch.

“Kiếm gãy thì sao?” Hắn nhặt nửa thanh kiếm còn lại, mũi kiếm chỉ xuống đất. “Vòng này chưa khép, ta chưa thua.”",
    ),
    (
        "vong-xoay-tren-co-tay",
        2,
        "Nửa thanh kiếm",
        "Ba năm ở thôn dưới núi, Lâm Phong mài nửa thanh kiếm mỗi buổi sáng. Người trong thôn chỉ thấy một thanh niên trầm lặng chẻ củi thuê, không ai biết mỗi nhát chẻ đều là một đường kiếm.

Đêm nọ, vòng xoáy trên cổ tay tự xoay một vòng trọn vẹn. Nửa thanh kiếm ngân lên, chém đứt sợi mưa đang rơi trước mặt thành hai nửa không chạm đất.

Lão thợ rèn đầu thôn nhìn hồi lâu rồi nói: “Kiếm ý của ngươi không nằm ở lưỡi kiếm. Nó nằm ở chỗ ngươi không chịu buông.”",
    ),
    (
        "vong-xoay-tren-co-tay",
        3,
        "Đại hội tông môn",
        "Tại đại hội tông môn, một thiếu niên áo vải bước lên đài. Không ai nhận ra hắn, cho đến khi vòng xoáy trên cổ tay sáng lên và nửa thanh kiếm gãy ngân lên tiếng kiếm ý đầu tiên.

“Lâm Phong?” Trưởng lão chủ trì đứng bật dậy. “Ngươi… ngươi đã bị trục xuất!” Thiếu niên mỉm cười, mũi kiếm vẽ một vòng tròn hoàn hảo trong không khí.

“Ta trở về để khép vòng này.” Kiếm ý thành hình — không phải một đường thẳng, mà là một vòng xoáy nuốt trọn mọi đòn tấn công rồi trả lại gấp đôi. Cả quảng trường lặng đi.",
    ),
    (
        "hop-kim-cham-xuong-pho",
        1,
        "Xuống núi",
        "Diệp Phàm xuống núi vào một buổi sáng đầy sương, hộp kim châm đeo sau lưng, trong túi chỉ có ba đồng tiền và lời dặn của sư phụ: cứu người trước, hỏi tiền sau.

Xe buýt vào thành phố chật kín người. Một bà cụ ngất ngay cạnh ghế của cậu, cả xe hoảng loạn, chỉ có Diệp Phàm bình tĩnh mở hộp kim, châm ba huyệt trong chưa đầy một phút.

Bà cụ tỉnh lại, nắm tay cậu không buông: “Cháu là bác sĩ à? Bệnh viện nhà bà đang thiếu người như cháu đấy.”",
    ),
    (
        "hop-kim-cham-xuong-pho",
        2,
        "Phòng cấp cứu",
        "Bệnh viện thành phố không nhận người không bằng cấp, dù bà cụ có nói thế nào. Diệp Phàm đành ngồi ở ghế đá trước cổng, ai đi qua đau ở đâu cậu chỉ cách day huyệt ở đó.

Đến chiều, một ca cấp cứu bị trả về vì hết giường. Diệp Phàm bước tới, xin mười phút. Mười phút sau bệnh nhân mở mắt, và vị trưởng khoa đứng lặng nhìn hộp kim châm cũ kỹ.

“Cậu học ở đâu?” Trưởng khoa hỏi. Diệp Phàm gãi đầu: “Trên núi ạ. Sư phụ cháu bảo, y thuật mà không cứu được người thì chỉ là trò múa kim.”",
    ),
    (
        "hop-kim-cham-xuong-pho",
        3,
        "Lời dặn của sư phụ",
        "Tin đồn về chàng trai châm cứu trước cổng bệnh viện lan khắp khu phố. Người xếp hàng dài hơn mỗi ngày, mà Diệp Phàm vẫn không lấy tiền của người nghèo.

Một công ty dược tìm đến, đề nghị mua lại “bí quyết” với giá đủ mua cả quả núi. Cậu lắc đầu: “Sư phụ cháu dặn, kim châm cứu người, không cứu túi tiền.”

Tối đó cậu viết thư lên núi, kể hết mọi chuyện. Cuối thư cậu hỏi: “Sư phụ, thành phố này bệnh nhiều hơn núi mình. Cháu ở lại thêm một thời gian, được không?”",
    ),
    (
        "hop-dong-ca-phe-it-duong",
        1,
        "Điều khoản thứ bảy",
        "Hợp đồng hôn nhân dày mười hai trang. Tô Thanh đọc kỹ từng dòng, rồi dừng ở điều khoản thứ bảy: không được yêu đối phương trong thời hạn một năm.

“Điều khoản này thừa,” cô nói. Vị tổng tài đối diện ngẩng lên khỏi tập hồ sơ: “Thừa hay không, ký rồi sẽ biết.” Anh ta đẩy ly cà phê về phía cô — ít đường, đúng khẩu vị cô chưa từng nói ra.

Cô ký. Ngoài cửa sổ, mưa bắt đầu rơi trên thành phố, và một năm bắt đầu đếm ngược.",
    ),
    (
        "hop-dong-ca-phe-it-duong",
        2,
        "Cà phê ít đường",
        "Sống chung một mái nhà, Tô Thanh phát hiện người đàn ông lạnh lùng ấy có những thói quen rất nhỏ: xếp dép ngay ngắn, tưới cây lúc sáu giờ, và luôn pha hai ly cà phê.

“Anh nhớ khẩu vị của tôi từ khi nào?” cô hỏi. Anh ta đáp không nhìn lên: “Từ buổi ký hợp đồng. Tôi nhớ mọi thứ thuộc về… hợp đồng.”

Cô cười, không vạch trần. Nhưng tối đó, cô lén sửa điều khoản thứ bảy trong bản sao của mình thành một dấu hỏi.",
    ),
    (
        "hop-dong-ca-phe-it-duong",
        3,
        "Một năm đếm ngược",
        "Còn ba mươi ngày nữa là hết hạn hợp đồng. Tô Thanh bắt đầu dọn dần sách của mình vào thùng, chậm đến mức chính cô cũng nhận ra mình đang trì hoãn.

Anh ta đứng ở cửa thư viện, nhìn thùng sách hồi lâu: “Điều khoản cuối cùng, em đọc chưa?” Cô lắc đầu. Anh ta đưa bản hợp đồng, trang cuối có một dòng viết tay.

“Hết hạn thì gia hạn vô thời hạn, nếu cả hai cùng muốn.” Ngoài kia mưa lại rơi, và lần này cô pha cà phê — hai ly, ít đường.",
    ),
    (
        "thanh-kiem-go-cua-cha",
        1,
        "Rời thôn nhỏ",
        "Cố Trường Ca rời thôn vào ngày lúa chín, mang theo thanh kiếm gỗ cha đẽo năm cậu mười tuổi và một câu hỏi chưa có lời đáp: kiếm đạo là để giết người hay để giữ người?

Mẹ gói cho cậu nắm cơm và chiếc khăn thêu hoa sen. “Đi đến đâu cũng nhớ đường về,” bà dặn. Cậu vái ba vái trước sân nhà rồi bước qua cầu tre.

Con đường đất dẫn ra giang hồ dài hơn cậu tưởng. Nhưng thanh kiếm gỗ trên lưng nhẹ như một lời hứa.",
    ),
    (
        "thanh-kiem-go-cua-cha",
        2,
        "Quán trọ bên sông",
        "Đêm đầu tiên xa nhà, quán trọ bên sông đông khách giang hồ. Một kiếm khách trẻ cười thanh kiếm gỗ của cậu: “Kiếm này chém được ai?”

Chưa dứt lời, bọn cướp ập vào quán. Cố Trường Ca không rút kiếm gỗ để chém — cậu dùng nó gạt đổ ngọn đèn, kéo bà chủ quán ra sau quầy, và đỡ một nhát dao bằng chính vỏ kiếm.

Khi quan binh tới nơi, kiếm khách trẻ kia chắp tay: “Kiếm của huynh không chém người. Nó giữ người. Tại hạ phục.”",
    ),
    (
        "thanh-kiem-go-cua-cha",
        3,
        "Câu trả lời đầu tiên",
        "Sáng hôm sau, bà chủ quán nhất quyết không lấy tiền trọ, còn gói thêm bánh cho cậu mang đi. “Kiếm khách tốt bụng,” bà nói, “đi đâu cũng có người thương.”

Cố Trường Ca đi dọc bờ sông, nghĩ về câu hỏi của cha. Có lẽ đáp án không nằm ở cuối con đường, mà ở từng người cậu giữ được dọc đường.

Cậu rút kiếm gỗ, vẽ một đường kiếm chậm rãi trong gió sớm. Lần đầu tiên, thanh kiếm gỗ nghe như có tiếng ngân rất khẽ.",
    ),
];

fn chapter_title_text(slug: &str, title: &str, number: i32) -> (String, String) {
    const TITLES: &[&str] = &[
        "Khởi đầu mới",
        "Bước ngoặt",
        "Người khách lạ",
        "Đêm không ngủ",
        "Lời hứa cũ",
        "Vết nứt",
        "Đường về",
        "Thử thách đầu tiên",
        "Bí mật hé mở",
        "Không lùi bước",
    ];
    if let Some((_, _, chapter_title, text)) = SPECIAL_CHAPTERS
        .iter()
        .find(|(s, n, _, _)| *s == slug && *n == number)
    {
        return ((*chapter_title).to_string(), (*text).to_string());
    }
    let idx = usize::try_from(number).unwrap_or(1).saturating_sub(1) % TITLES.len();
    (TITLES[idx].to_string(), chapter_text(title, number))
}

fn synopsis(slug: &str, title: &str) -> String {
    let text = match slug {
        "thanh-kiem-go-cua-cha" => {
            "Cố Trường Ca rời thôn với thanh kiếm gỗ cha đẽo, đi tìm đáp án: kiếm đạo là để giết người hay để giữ người?"
        }
        "ngai-vang-lan-thu-hai" => {
            "Vị vua trẻ tỉnh lại trước ngày đăng cơ, quyết không lặp lại những sai lầm đã đưa vương triều đến bờ vực."
        }
        "hop-kim-cham-xuong-pho" => {
            "Thần y trẻ xuống phố mở phòng khám nhỏ, chữa bệnh cho người nghèo và vướng vào những ca bệnh không ai dám nhận."
        }
        "ba-tram-nam-sau-loi-hua" => {
            "Ba trăm năm sau lời hứa dưới gốc đào, người ấy trở về — còn nàng vẫn giữ nguyên một chiếc trâm gỗ."
        }
        "hop-dong-ca-phe-it-duong" => {
            "Một bản hợp đồng hôn nhân, hai ly cà phê ít đường, và điều khoản cuối cùng không ai dám đọc to."
        }
        "nguoi-tro-ve-sau-muoi-nam" => {
            "Mười năm xa nhà, người lính trở về thị trấn cũ, nơi mọi thứ đã đổi khác trừ một lời hẹn."
        }
        "nhiem-vu-moi-buoi-sang" => {
            "Mỗi sáng thức dậy là một nhiệm vụ mới: hoàn thành thì được thưởng, thất bại thì mất một ngày tuổi thọ."
        }
        "vong-xoay-tren-co-tay" => {
            "Bị đuổi khỏi tông môn, Lâm Phong phát hiện vòng xoáy trên cổ tay là chìa khóa của một truyền thừa thất truyền."
        }
        "quan-nuoc-ben-ben-song" => {
            "Quán nước nhỏ bên bến sông, nơi mỗi vị khách ghé qua đều để lại một câu chuyện."
        }
        "chiec-o-mua-mua" => {
            "Chiếc ô bị bỏ quên trong cơn mưa đầu mùa đưa hai người xa lạ vào cùng một mái hiên, rồi cùng một đời."
        }
        "tieng-go-cua-luc-ba-gio" => {
            "Ba giờ sáng, tiếng gõ cửa vang lên đều đặn bảy đêm liền. Đêm thứ tám, cô quyết định mở cửa."
        }
        "ban-do-ve-tay-cua-ong" => {
            "Tấm bản đồ vẽ tay của ông nội dẫn hai anh em qua những con đường không có trên bất kỳ bản đồ nào."
        }
        _ => return format!("Truyện mẫu bịa cho bản demo 0.9: {title}."),
    };
    text.to_string()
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
    seed_reader_shelf(pool).await?;
    seed_ratings(pool).await?;
    println!(
        "seeded demo data: {} stories, {total_chapters} chapters, 3 users (docgia/tacgia/quantri)",
        STORIES.len()
    );
    Ok(())
}

/// The demo reader already reads five stories, follows three, rated and
/// commented, so the bookshelf, story and admin screens show real rows.
async fn seed_reader_shelf(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    let shelf: &[(&str, i32, bool)] = &[
        ("vong-xoay-tren-co-tay", 12, true),
        ("thanh-kiem-go-cua-cha", 7, true),
        ("hop-dong-ca-phe-it-duong", 5, true),
        ("tieng-go-cua-luc-ba-gio", 3, false),
        ("ban-do-ve-tay-cua-ong", 2, false),
    ];
    for (slug, chapter, following) in shelf {
        sqlx::query(
            "insert into library.entries (user_id, story_id, in_reading, following, updated_at) \
             select u.id, s.id, true, $3, now() - ($2 || ' hours')::interval \
             from identity.users u, catalog.stories s \
             where u.handle = 'docgia' and s.slug = $1",
        )
        .bind(slug)
        .bind(chapter)
        .bind(following)
        .execute(pool)
        .await?;
        sqlx::query(
            "insert into library.progress (user_id, story_id, chapter_number, updated_at) \
             select u.id, s.id, $2, now() - ($2 || ' hours')::interval \
             from identity.users u, catalog.stories s \
             where u.handle = 'docgia' and s.slug = $1",
        )
        .bind(slug)
        .bind(chapter)
        .execute(pool)
        .await?;
        sqlx::query(
            "insert into library.read_chapters (user_id, story_id, chapter_number) \
             select u.id, s.id, g from identity.users u, catalog.stories s, \
             generate_series(1, $2) g where u.handle = 'docgia' and s.slug = $1",
        )
        .bind(slug)
        .bind(chapter)
        .execute(pool)
        .await?;
        sqlx::query(
            "insert into community.ratings (user_id, story_id, score) \
             select u.id, s.id, 5 from identity.users u, catalog.stories s \
             where u.handle = 'docgia' and s.slug = $1",
        )
        .bind(slug)
        .execute(pool)
        .await?;
    }
    for (slug, body) in [
        (
            "vong-xoay-tren-co-tay",
            "Đoạn vòng xoáy thứ hai đỉnh thật sự!",
        ),
        ("thanh-kiem-go-cua-cha", "Kiếm gỗ mà giữ được người, hay."),
        (
            "hop-dong-ca-phe-it-duong",
            "Điều khoản cuối cùng làm mình tò mò quá.",
        ),
    ] {
        sqlx::query(
            "insert into community.comments (id, story_id, user_id, body) \
             select $3, s.id, u.id, $2 from identity.users u, catalog.stories s \
             where u.handle = 'docgia' and s.slug = $1",
        )
        .bind(slug)
        .bind(body)
        .bind(Uuid::now_v7())
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Every story rated by the demo reader and admin (4 or 5, varying by
/// story), so no card shows an empty rating. The shelf's own 5s stay.
async fn seed_ratings(pool: &sqlx::PgPool) -> anyhow::Result<()> {
    for (index, (_, slug, _, _, _)) in STORIES.iter().enumerate() {
        let base = if index % 3 == 0 { 5 } else { 4 };
        for (handle, score) in [("docgia", base), ("quantri", 9 - base)] {
            sqlx::query(
                "insert into community.ratings (user_id, story_id, score) \
                 select u.id, s.id, $3 from identity.users u, catalog.stories s \
                 where u.handle = $1 and s.slug = $2 on conflict do nothing",
            )
            .bind(handle)
            .bind(slug)
            .bind(score)
            .execute(pool)
            .await?;
        }
    }
    Ok(())
}

async fn seed_stories(pool: &sqlx::PgPool, author_id: Uuid) -> anyhow::Result<i32> {
    let mut total_chapters = 0;
    for (index, (title, slug, genre, chapters, colour)) in STORIES.iter().enumerate() {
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
        .bind(synopsis(slug, title))
        .bind(cover_id)
        .bind(chapters)
        .bind(i64::from(*chapters) * 120)
        .execute(pool)
        .await?;
        // Invented read counts for the last 8 days so rankings, Home and
        // the story page look alive before the first real beacon: a few
        // thousand a day, tens of thousands in total per story.
        for day_ago in 0..8_i32 {
            let seed_no = i32::try_from(index).unwrap_or(0);
            let reads = 2_400 + ((seed_no * 7_919 + day_ago * 1_049) % 9_600);
            sqlx::query(
                "insert into stats.story_stats_daily (story_id, day, reads) \
                 values ($1, current_date - $2, $3)",
            )
            .bind(story_id)
            .bind(day_ago)
            .bind(reads)
            .execute(pool)
            .await?;
        }
        sqlx::query(
            "insert into catalog.story_genres (story_id, genre_slug) \
             select $1, slug from catalog.genres where name = $2 \
             on conflict do nothing",
        )
        .bind(story_id)
        .bind(genre)
        .execute(pool)
        .await?;

        for number in 1..=*chapters {
            let chapter_id = Uuid::now_v7();
            let revision_id = Uuid::now_v7();
            let (chapter_title, text) = chapter_title_text(slug, title, number);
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
            .bind(&chapter_title)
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
