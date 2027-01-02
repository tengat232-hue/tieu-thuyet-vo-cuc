//! Acceptance tests for CT-05: finding stories, and the job behind it.
//!
//! PROTECTED: a module branch must not change this file.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use catalog::api::{
    ContentRef, LengthFilter, SortOrder, StoryProgress, find_stories, hide, restore, search_words,
    suggest_entries, testing,
};
use kernel::{Cursor, normalize_vi, slugify};
use serde_json::Value;
use sqlx::PgConnection;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use super::slow::{Answered, Filter, Slow, one_edit};
use super::support::{
    Random, SEARCH_JOB, Tale, World, ask, at, author, chapter, ids, insert, moderator, modules,
    repo_file, run, shelf, story, syllables, tag, until_waiting, words,
};

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn letter(random: &mut Random) -> char {
    char::from(b'a' + u8::try_from(random.below(26)).unwrap())
}

/// `word` with one error of this kind, or nothing when the word does not allow it.
fn with_error(word: &str, kind: usize, random: &mut Random) -> Option<String> {
    let mut letters: Vec<char> = word.chars().collect();
    let place = random.below(letters.len());
    match kind {
        0 => {
            letters.remove(place);
        }
        1 => letters.insert(random.below(word.len() + 1), letter(random)),
        2 => letters[place] = letter(random),
        _ => {
            let place = place.min(letters.len() - 2);
            letters.swap(place, place + 1);
        }
    }
    let wrong: String = letters.iter().collect();
    // The search corrects only words of 3 letters and more.
    (wrong != word && wrong.len() >= 3).then_some(wrong)
}

#[tokio::test]
async fn one_typo_found() {
    let mut random = Random::new();
    let syllables = syllables(&mut random);
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let mut seen = HashSet::new();
    let mut tales = Vec::new();
    while tales.len() < 20_000 {
        let count = 3 + random.below(4);
        let title: Vec<String> = (0..count)
            .map(|_| capital(random.pick(&syllables)))
            .collect();
        let title = title.join(" ");
        if seen.insert(normalize_vi(&title)) {
            let mut tale = Tale::new(who, &title);
            tale.reads = i64::try_from(random.below(100_000)).unwrap();
            tales.push(tale);
        }
    }
    insert(&mut conn, &tales).await;
    drop(conn);
    world.refresh().await;

    for number in 0..120 {
        let tale = random.pick(&tales);
        let question = match number % 3 {
            0 => tale.title.clone(),
            1 => normalize_vi(&tale.title),
            _ => tale.title.nfd().collect(),
        };
        let found = world.find(&question).await;
        assert_eq!(ids(&found).first(), Some(&tale.id), "{question:?}");
    }

    let (mut asked, mut good) = (0, 0);
    let mut lost = Vec::new();
    while asked < 180 {
        let tale = random.pick(&tales);
        let mut question = words(&tale.title);
        let place = (asked / 4) % question.len();
        if question[place].len() < 3 {
            continue;
        }
        let Some(wrong) = with_error(&question[place], asked % 4, &mut random) else {
            continue;
        };
        question[place] = wrong;
        let question = question.join(" ");
        let found = world.find(&question).await;
        asked += 1;
        if ids(&found).iter().take(5).any(|id| *id == tale.id) {
            good += 1;
        } else {
            lost.push(format!("{question:?} for {:?}", tale.title));
        }
    }
    assert!(good * 100 >= asked * 95, "{good} of {asked}: {lost:#?}");
}

#[tokio::test]
async fn unrelated_not_found() {
    let world = World::new().await;
    let titles = ["Toàn Năng Pháp Sư", "Vô Địch", "Tà", "Kiếm Tôn Bất Diệt"];
    let made = shelf(&world, &titles).await;
    for question in [
        "toan chuc cao thu",
        "vo cuc",
        // Two errors in one word; one error in each of two words.
        "kxxm ton",
        "kiemab ton",
        "kiam tan",
        "kiem ton bat dixx",
        // Words of two letters must be right.
        "va dich",
        "ti",
    ] {
        let found = world.find(question).await;
        assert_eq!(ids(&found), [] as [Uuid; 0], "{question:?}");
        assert_eq!(found.corrected, None, "{question:?}");
    }
    let found = world.find("ta").await;
    assert_eq!((ids(&found), found.corrected), (vec![made[2]], None));
    // The same words with one error are found, so the silence above means something.
    for (question, number, corrected) in [
        ("kiam ton", 3, "kiem ton"),
        ("Kiếm Tôm", 3, "kiem ton"),
        ("ikem ton bat diet", 3, "kiem ton bat diet"),
        ("vo dcih", 1, "vo dich"),
        ("toan nangg phap su", 0, "toan nang phap su"),
    ] {
        let found = world.find(question).await;
        assert_eq!(ids(&found), [made[number]], "{question:?}");
        assert_eq!(found.corrected.as_deref(), Some(corrected), "{question:?}");
    }
    // The beginning of a word is no error, also next to a corrected word.
    let found = world.find("phap s").await;
    assert_eq!((ids(&found), found.corrected), (vec![made[0]], None));
    let found = world.find("kiem ton batt di").await;
    assert_eq!(ids(&found), [made[3]]);
    assert_eq!(found.corrected.as_deref(), Some("kiem ton bat di"));
    // A corrected last word is a whole word, not a beginning: "di" is no known word.
    shelf(&world, &["Mai", "Mãi Mãi", "Maikal"]).await;
    testing::clear_caches();
    let found = world.find("mxai").await;
    assert_eq!(ids(&found).len(), 2, "Maikal is not one error away");
}

/// Five right results: no correction. Four: the corrected ones come after them.
#[tokio::test]
async fn corrections_fill_up_fewer_than_five() {
    let world = World::new().await;
    let titles = [
        "Kiếm Tôn Một",
        "Kiếm Tôn Hai",
        "Kiếm Tôn Ba",
        "Kiếm Tôn Bốn",
    ];
    let four = shelf(&world, &titles).await;
    let near = shelf(&world, &["Kiếm Tông"]).await;
    let other = shelf(&world, &["Kiếm Tân"]).await;
    // "ton" is also the beginning of "tong", so that one is no correction.
    let found = world.find("kiem ton").await;
    let all: BTreeSet<Uuid> = ids(&found).into_iter().collect();
    assert_eq!(all, four.iter().chain(&near).copied().collect());
    assert_eq!(found.corrected, None, "five are enough");

    let target = ContentRef::Story(story(four[0]));
    hide(&mut *world.conn().await, &moderator(), target, "x")
        .await
        .expect("hide");
    let found = world.find("kiem ton").await;
    assert_eq!(ids(&found).len(), 5);
    assert_eq!(ids(&found)[4], other[0], "corrected ones come last");
    assert_eq!(found.corrected.as_deref(), Some("kiem tan"));
}

#[tokio::test]
async fn exact_title_first_even_if_unpopular() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let mut tales: Vec<Tale> = (0..5_000)
        .map(|n| {
            let mut tale = Tale::new(who, &format!("Vua {n} Của Vô Cực"));
            tale.reads = 1_000 + n;
            tale.last = 1;
            tale
        })
        .collect();
    for title in ["Vô Cực", "Vô – Cực!", "Vô Cực Kiếm Đạo", "Kiếm Đạo Vô Cực"] {
        let mut tale = Tale::new(who, title);
        tale.last = 20_000;
        tales.push(tale);
    }
    let [exact, dash, begins, lost] = [5_000, 5_001, 5_002, 5_003].map(|n| tales[n].id);
    insert(&mut conn, &tales).await;
    drop(conn);
    world.refresh().await;

    for question in ["vo cuc", "Vô Cực", "VO  CUC"] {
        let mut query = ask(question);
        let mut all = Vec::new();
        loop {
            let found = world.try_at(query.clone(), at(0)).await.expect("a page");
            all.extend(ids(&found));
            query.page.cursor = found.next_cursor;
            if query.page.cursor.is_none() {
                break;
            }
            assert!(all.len() < 2_000, "pages without an end");
        }
        assert_eq!(all[..2], [dash, exact], "{question:?}");
        assert!(all.contains(&begins), "a title that begins like this");
        // Accepted by the design: 500 popular ones, and this one is not among them.
        assert!(!all.contains(&lost));
        assert_eq!(all.len(), 503);
    }
}

#[tokio::test]
async fn strange_input_is_harmless() {
    let world = World::new().await;
    let made = shelf(&world, &["Kiếm Tôn", "Tà Đế", "Năm 1e5 và 3.5"]).await;
    for question in [
        "kiem | ton",
        "kiem:* & !ton",
        "(kiem) <-> ton",
        "\"kiem\" 'ton'",
        "kiem\\ton%",
        "%kiem_ton%",
        "kiem\0ton",
        "\u{202E}kiem\u{200B} ton\u{2066}",
        "kiem\r\n\tton",
        "<b>kiem</b> ton",
        "😀 kiem ton 🔥",
        "ton kiem",
    ] {
        let found = world.find(question).await;
        // "b" stands in no story.
        let expected = if question.contains("<b>") {
            vec![]
        } else {
            vec![made[0]]
        };
        assert_eq!(ids(&found), expected, "{question:?}");
    }
    assert_eq!(ids(&world.find("nam 1e5 va 3.5").await), [made[2]]);
    for question in [
        "",
        "   ",
        "&|!:*'",
        "\"",
        "'",
        "\\",
        "%",
        "_",
        "\0",
        "\u{301}",
        "\u{301}\u{309}\u{323}",
        "\u{202E}\u{200B}",
        "😀",
        "-- ; :* <->",
        "ki%",
        "kiem' or 1=1",
    ] {
        let found = world.find(question).await;
        // "ki" is a beginning of a word.
        let expected = if question == "ki%" {
            vec![made[0]]
        } else {
            vec![]
        };
        assert_eq!(ids(&found), expected, "{question:?}");
        assert_eq!(found.next_cursor, None, "{question:?}");
        assert_eq!(found.corrected, None, "{question:?}");
    }

    // Characters are counted in the composed form, without the spaces around the text.
    let long = "ế".repeat(100);
    let decomposed: String = long.nfd().collect();
    let in_spaces = format!("  {long}  ");
    let nine = "a b c d e f g h i";
    for question in [&*long, &*decomposed, &*in_spaces, &nine[..15], "²½ ß İ 道"] {
        let found = world.try_at(ask(question), at(0)).await;
        assert_eq!(ids(&found.expect("allowed")), [] as [Uuid; 0]);
    }
    let too_long = "ế".repeat(101);
    let both = format!("{nine} {too_long}");
    for (question, why) in [
        (&*too_long, "too_long"),
        (&*both, "too_long"),
        (nine, "too_many_words"),
        ("a-b-c-d-e-f-g-h-i", "too_many_words"),
    ] {
        let refused = world.try_at(ask(question), at(0)).await;
        let refused = refused.expect_err(question);
        assert_eq!((refused.status, refused.code), (422, "catalog.bad_filter"));
        let fields: Vec<(&str, &str)> = refused
            .fields
            .iter()
            .flatten()
            .map(|(field, why)| (field.as_str(), *why))
            .collect();
        assert_eq!(fields, [("q", why)], "{question:?}");
    }
}

/// The shared vectors: what is stored and what is asked go through the same function.
#[tokio::test]
async fn every_spelling_finds_the_title() {
    let file = repo_file("testdata/vectors/text.normalize_vi.json");
    let vectors: Value = serde_json::from_str(&file).expect("JSON");
    let cases = vectors["cases"].as_array().expect("cases");
    assert!(cases.len() >= 10);
    let mut titles = vec!["Đao Khách", "Ưng Vương Ở Đâu", "Ăn Mày"];
    for case in cases {
        let [name, input, expected] = ["name", "input", "expected"].map(|k| case[k].as_str());
        let (input, expected) = (input.unwrap(), expected.unwrap());
        let parts = expected.split(|c: char| !c.is_alphanumeric());
        let parts: Vec<&str> = parts.filter(|word| !word.is_empty()).collect();
        assert_eq!(search_words(input), parts, "{name:?}");
        if (1..=8).contains(&parts.len()) && input.chars().count() <= 100 {
            titles.push(input);
        }
    }
    let world = World::new().await;
    let made = shelf(&world, &titles).await;
    for (title, id) in titles.iter().zip(made) {
        let plain = normalize_vi(title);
        for question in [
            (*title).to_owned(),
            title.nfd().collect(),
            title.nfc().collect(),
            title.to_uppercase(),
            title.to_lowercase(),
            plain.to_uppercase(),
            format!(" \u{3000}{}  ", plain.replace(' ', "   ")),
            plain,
        ] {
            let found = world.find(&question).await;
            // Some vectors are the same words in another spelling: all of them stand first.
            let first = found
                .items
                .iter()
                .take_while(|hit| words(&hit.card.title) == words(title));
            let first: Vec<Uuid> = first.map(|hit| hit.card.id.as_uuid()).collect();
            assert!(first.contains(&id), "{question:?} for {title:?}: {first:?}");
        }
    }
    // One mark more or less is no error, one letter is.
    assert_eq!(world.find("đáo khach").await.corrected, None);
}

const SORTS: [SortOrder; 5] = [
    SortOrder::Relevance,
    SortOrder::Updated,
    SortOrder::New,
    SortOrder::Reads,
    SortOrder::Rating,
];

/// 1,500 stories with few words, so that there are many equal values and common words.
async fn random_stories(conn: &mut PgConnection, random: &mut Random) -> Vec<Tale> {
    const TITLE: [&str; 14] = [
        "Kiếm", "Tôn", "Tồn", "Tông", "Vô", "Cực", "Cục", "Đạo", "Đao", "Ma", "Mã", "Thần", "Thân",
        "Long",
    ];
    run(
        conn,
        "insert into catalog.genres (id, parent_id, slug, name)
         values (30001, null, 'acc-cha', 'Loại cha'), (30002, 30001, 'acc-con', 'Loại con')
         on conflict do nothing",
    )
    .await;
    let mut pens = Vec::new();
    for name in ["Mộc Lan", "Kiếm Khách", "Đạo-Nhân"] {
        pens.push((author(conn, name).await, name));
    }
    let mut labels = Vec::new();
    for name in ["Tu Luyện", "Hệ Thống", "Báo Thù"] {
        labels.push((tag(conn, name).await, name.to_owned()));
    }
    let mut tales = Vec::new();
    for _ in 0..1_500 {
        let count = 1 + random.below(4);
        let title: Vec<&str> = (0..count).map(|_| *random.pick(&TITLE)).collect();
        let (who, pen_name) = *random.pick(&pens);
        let mut tale = Tale::new(who, &title.join(*random.pick(&[" ", " ", "-", ": "])));
        tale.id = random.id();
        pen_name.clone_into(&mut tale.pen_name);
        let about = (0..random.below(5)).map(|_| *random.pick(&TITLE));
        let about: Vec<&str> = about.chain(["truyện."]).collect();
        tale.synopsis = about.join(", ");
        tale.state = *random.pick(&["approved", "approved", "approved", "approved", "hidden"]);
        tale.progress = *random.pick(&["ongoing", "completed", "hiatus"]);
        tale.chapters = *random.pick(&[0, 1, 99, 100, 500, 501]);
        tale.reads = *random.pick(&[0, 0, 7, 500, 90_000]);
        tale.rating = *random.pick(&[3.5, 4.0, 4.25]);
        tale.last = i64::try_from(random.below(6) * 300).unwrap();
        tale.first = tale.last + i64::try_from(random.below(4) * 100).unwrap();
        tale.genre = *random.pick(&[None, Some(30001), Some(30002)]);
        for label in &labels {
            if random.below(4) == 0 {
                tale.tags.push(label.clone());
            }
        }
        tales.push(tale);
    }
    insert(conn, &tales).await;
    tales
}

#[tokio::test]
async fn order_and_pages_equal_the_reference() {
    const WORDS: [&str; 20] = [
        "kiem", "ton", "tong", "vo", "cuc", "dao", "ma", "than", "long", "luyen", "thong", "moc",
        "truyen", "k", "t", "tho", "kim", "logn", "cucc", "lan",
    ];
    for (a, b, expected) in [
        ("ton", "tong", true),
        ("ton", "tn", true),
        ("ton", "tan", true),
        ("ton", "tno", true),
        ("ton", "ton", false),
        ("ton", "not", false),
        ("ton", "to", true),
        ("abcd", "badc", false),
    ] {
        assert_eq!(one_edit(a, b), expected, "{a} {b}");
    }
    let mut random = Random::new();
    let world = World::new().await;
    let mut conn = world.conn().await;
    let tales = random_stories(&mut conn, &mut random).await;
    world.refresh().await;
    let slow = Slow::new(&mut conn, &tales).await;
    let (mut full, mut corrections, mut several) = (0, 0, 0);
    for round in 0..150 {
        // First the word that finds more than 500 stories.
        let count = 1 + random.below(3);
        let text: Vec<&str> = (0..count).map(|_| *random.pick(&WORDS)).collect();
        let text = if round < 5 {
            "t".to_owned()
        } else {
            text.join(" ")
        };
        let sort = SORTS[round % SORTS.len()];
        let mut filter = Filter::default();
        let mut query = ask(&text);
        query.sort = sort;
        match round / 5 % 7 {
            1 => {
                filter.genre = Some(30002);
                query.genre_slug = Some("acc-con".to_owned());
            }
            2 => {
                filter.tag = Some("tu-luyen");
                query.tag_slug = Some("tu-luyen".to_owned());
            }
            3 => {
                filter.progress = Some("hiatus");
                query.progress = Some(StoryProgress::Hiatus);
            }
            4 => {
                let (length, chapters) = *random.pick(&[
                    (LengthFilter::Short, (1, 99)),
                    (LengthFilter::Medium, (100, 500)),
                    (LengthFilter::Long, (501, 9_999)),
                ]);
                filter.chapters = Some(chapters);
                query.length = Some(length);
            }
            _ => {}
        }
        let (expected, corrected) = slow.find(&mut conn, &text, filter, sort, 0).await;
        full += usize::from(expected.len() >= 500);
        corrections += usize::from(corrected.is_some());

        // Every later page is asked for days later: the order is that of the first page.
        let (mut read, mut seconds) = (Vec::new(), 0);
        loop {
            query.page.limit = u16::try_from(1 + random.below(50)).unwrap();
            let found = find_stories(&mut conn, query.clone(), at(seconds)).await;
            let found = found.unwrap_or_else(|e| panic!("{text:?}: {e}"));
            assert_eq!(found.corrected, corrected, "{text:?} {sort:?} {filter:?}");
            let hits = found.items.iter();
            let page: Vec<Answered> = hits
                .map(|hit| (hit.card.id.as_uuid(), hit.corrected.clone()))
                .collect();
            let end = read.len() + usize::from(query.page.limit);
            let end = end.min(expected.len());
            assert_eq!(
                page,
                expected[read.len()..end],
                "{text:?} {sort:?} {filter:?} from {}",
                read.len()
            );
            read.extend(page);
            seconds += 5 * 86_400;
            query.page.cursor = found.next_cursor;
            assert_eq!(query.page.cursor.is_some(), read.len() < expected.len());
            if query.page.cursor.is_none() {
                break;
            }
            several += 1;
        }
    }
    assert!(full >= 3, "no question finds more than 500 stories");
    assert!(corrections >= 5 && several >= 20, "{corrections} {several}");
}

/// A genre finds its sub-genres too, and a genre or tag that nobody knows finds nothing.
#[tokio::test]
async fn genre_and_tag_are_two_things() {
    let world = World::new().await;
    let mut conn = world.conn().await;
    run(
        &mut conn,
        "insert into catalog.genres (id, parent_id, slug, name)
         values (30001, null, 'acc-cha', 'Huyền Bí'), (30002, 30001, 'acc-con', 'Ly Kỳ')",
    )
    .await;
    let who = author(&mut conn, "Mộc Lan").await;
    let label = (tag(&mut conn, "Trọng Sinh").await, "Trọng Sinh".to_owned());
    let mut tales = [Tale::new(who, "Kiếm Một"), Tale::new(who, "Kiếm Hai")];
    tales[0].genre = Some(30002);
    tales[1].tags.push(label);
    insert(&mut conn, &tales).await;
    drop(conn);
    world.refresh().await;
    let [in_genre, with_tag] = [tales[0].id, tales[1].id];

    assert_eq!(ids(&world.find("trong sinh").await), [with_tag]);
    assert_eq!(ids(&world.find("moc lan").await).len(), 2, "the pen name");
    for name in ["huyen bi", "ly ky", "acc cha"] {
        assert_eq!(ids(&world.find(name).await), [] as [Uuid; 0], "{name}");
    }
    for (genre, label, expected) in [
        (Some("acc-cha"), None, vec![in_genre]),
        (Some("acc-con"), None, vec![in_genre]),
        (Some("trong-sinh"), None, vec![]),
        (Some("' or true --"), None, vec![]),
        (None, Some("trong-sinh"), vec![with_tag]),
        (None, Some("Trọng Sinh"), vec![with_tag]),
        (None, Some("acc-con"), vec![]),
        (Some("acc-con"), Some("trong-sinh"), vec![]),
    ] {
        let mut query = ask("kiem");
        query.genre_slug = genre.map(str::to_owned);
        query.tag_slug = label.map(str::to_owned);
        let found = world.try_at(query, at(0)).await.expect("an answer");
        assert_eq!(ids(&found), expected, "{genre:?} {label:?}");
    }

    // A blocked tag is out of the search, in every spelling, and comes back.
    world.block(&["tu luyen", "TRỌNG  SINH"]).await;
    world.refresh().await;
    assert_eq!(ids(&world.find("trong sinh").await), [] as [Uuid; 0]);
    assert_eq!(ids(&world.find("kiem hai").await), [with_tag]);
    let mut query = ask("kiem");
    query.tag_slug = Some("trong-sinh".to_owned());
    let found = world.try_at(query, at(0)).await.expect("an answer");
    assert_eq!(ids(&found), [] as [Uuid; 0], "a blocked tag as a filter");
    // Hiding and showing the story writes its row anew: the tag stays out.
    let mut conn = world.conn().await;
    chapter(&mut conn, with_tag).await;
    let target = ContentRef::Story(story(with_tag));
    hide(&mut conn, &moderator(), target, "x")
        .await
        .expect("hide");
    restore(&mut conn, &moderator(), target)
        .await
        .expect("restore");
    drop(conn);
    assert_eq!(ids(&world.find("kiem hai").await), [with_tag]);
    assert_eq!(ids(&world.find("trong sinh").await), [] as [Uuid; 0]);
    world.block(&[]).await;
    world.refresh().await;
    assert_eq!(ids(&world.find("trong sinh").await), [with_tag]);
}

#[tokio::test]
async fn hidden_stories_leave_no_trace() {
    let world = World::new().await;
    let made = shelf(&world, &["Kiếm Tom", "Kiếm Tôn", "Hắc Ám"]).await;
    let mut conn = world.conn().await;
    chapter(&mut conn, made[0]).await;
    for (question, id) in [("kiem tom", made[0]), ("hac am", made[2])] {
        assert_eq!(ids(&world.find(question).await)[0], id);
    }
    // From the same transaction on, without any job.
    for id in [made[0], made[2]] {
        let target = ContentRef::Story(story(id));
        hide(&mut conn, &moderator(), target, "x")
            .await
            .expect("hide");
    }
    // The word list still knows "tom" and "hac": that changes no answer.
    let found = world.find("hac am").await;
    assert_eq!((ids(&found), found.corrected), (vec![], None));
    let found = world.find("hac amm").await;
    assert_eq!((ids(&found), found.corrected), (vec![], None));
    let found = world.find("kiem tom").await;
    assert_eq!(ids(&found), [made[1]]);
    assert_eq!(found.corrected.as_deref(), Some("kiem ton"));
    let target = ContentRef::Story(story(made[0]));
    restore(&mut conn, &moderator(), target)
        .await
        .expect("restore");
    assert_eq!(ids(&world.find("kiem tom").await)[0], made[0]);

    // Rows that are left over, six for each reason, more than the five that are enough.
    let who = author(&mut conn, "Dạ Vũ").await;
    let mut left = Vec::new();
    for state in ["draft", "pending_review", "rejected", "hidden", "deleted"] {
        for _ in 0..6 {
            let mut tale = Tale::new(who, "Long Vương");
            tale.state = state;
            tale.reads = 1_000_000;
            left.push(tale);
        }
    }
    for _ in 0..12 {
        let mut tale = Tale::new(who, "Long Vương");
        tale.chapters = 0;
        left.push(tale);
    }
    let near = Tale::new(who, "Long Vườn");
    for tale in &mut left[36..] {
        tale.chapters = 1;
    }
    let soft: Vec<Uuid> = left[36..].iter().map(|tale| tale.id).collect();
    insert(&mut conn, &left).await;
    insert(&mut conn, std::slice::from_ref(&near)).await;
    sqlx::query("update catalog.stories set deleted_at = now() where id = any($1)")
        .bind(soft)
        .execute(&mut *conn)
        .await
        .expect("delete");
    world.refresh().await;
    testing::clear_caches();
    let rows = "select count(*) from catalog.story_search r join catalog.stories s
                    on s.id = r.story_id where s.title = 'Long Vương'";
    let rows: i64 = sqlx::query_scalar(rows)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(rows, 0, "the job writes rows of stories that nobody may see");
    run(
        &mut conn,
        "insert into catalog.story_search (story_id, doc, title_norm, popularity, last_chapter_at)
         select id, setweight('long:1 vuong:2'::tsvector, 'A'), 'long vuong', 1, last_chapter_at
         from catalog.stories where title = 'Long Vương'",
    )
    .await;
    let found = world.find("long vuong").await;
    assert_eq!(ids(&found), [near.id], "counted although nobody sees them");
    assert_eq!(found.corrected.as_deref(), Some("long vuon"));
    assert_eq!(found.next_cursor, None);
    let entries = suggest_entries(&mut conn, None, 1_000).await.unwrap();
    assert!(entries.iter().all(|entry| entry.title != "Long Vương"));
    world.refresh().await;
    let stale: i64 = sqlx::query_scalar(
        "select count(*) from catalog.story_search where title_norm = 'long vuong'",
    )
    .fetch_one(&mut *conn)
    .await
    .unwrap();
    assert_eq!(stale, 0, "the job takes left-over rows away");
}

/// A story of an open page is hidden between two pages: no other one is lost or repeated.
#[tokio::test]
async fn border_story_disappears() {
    let world = World::new().await;
    let titles: Vec<String> = (0..9).map(|n| format!("Kiếm {n}")).collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    shelf(&world, &titles).await;
    let all = ids(&world.find("kiem").await);
    assert_eq!(all.len(), 9);
    let mut query = ask("kiem");
    query.page.limit = 3;
    let first = world.try_at(query.clone(), at(0)).await.expect("page 1");
    assert_eq!(ids(&first), all[..3]);
    let target = ContentRef::Story(story(all[2]));
    hide(&mut *world.conn().await, &moderator(), target, "x")
        .await
        .expect("hide");
    query.page.cursor = first.next_cursor;
    let second = world.try_at(query.clone(), at(0)).await.expect("page 2");
    assert_eq!(ids(&second), all[3..6]);
    query.page.cursor = second.next_cursor;
    let third = world.try_at(query, at(0)).await.expect("page 3");
    assert_eq!(ids(&third), all[6..]);
    assert_eq!(third.next_cursor, None, "the last page is exactly full");
}

#[tokio::test]
async fn foreign_cursor_is_refused() {
    let world = World::new().await;
    shelf(&world, &["Kiếm Tôn", "Kiếm Đạo", "Kiếm Ma"]).await;
    let mut query = ask("Kiếm");
    query.page.limit = 1;
    let first = world.try_at(query.clone(), at(0)).await.expect("page 1");
    let cursor = first.next_cursor.expect("more pages");
    query.page.cursor = Some(cursor.clone());
    for same in ["Kiếm", " KIEM ", "kiem!"] {
        let mut same = ask(same);
        same.page = query.page.clone();
        same.page.limit = 2;
        let found = world.try_at(same, at(0)).await.expect("the same question");
        assert_eq!(found.items.len(), 2);
    }
    let mut other = [
        ("text", ask("kiem ton")),
        ("sort", ask("kiem")),
        ("genre", ask("kiem")),
        ("tag", ask("kiem")),
        ("progress", ask("kiem")),
        ("length", ask("kiem")),
    ]
    .to_vec();
    other[1].1.sort = SortOrder::Reads;
    other[2].1.genre_slug = Some("tien-hiep".to_owned());
    other[3].1.tag_slug = Some("tu-luyen".to_owned());
    other[4].1.progress = Some(StoryProgress::Ongoing);
    other[5].1.length = Some(LengthFilter::Short);
    for (_, query) in &mut other {
        query.page.cursor = Some(cursor.clone());
    }
    let broken = [
        String::new(),
        "%".to_owned(),
        "bnVsbA".to_owned(),
        "W10".to_owned(),
        cursor.as_str()[..cursor.as_str().len() / 2].to_owned(),
        format!("{}A", cursor.as_str()),
    ];
    for raw in broken {
        let mut query = ask("kiem");
        query.page.cursor = Some(Cursor::from_raw(&raw));
        other.push(("broken", query));
    }
    for (what, query) in other {
        let refused = world.try_at(query, at(0)).await.expect_err(what);
        let seen = (refused.status, refused.code);
        assert_eq!(seen, (422, "pagination.bad_cursor"), "{what}");
        assert!(refused.fields.is_none_or(|f| f.is_empty()), "{what}");
    }
}

/// The rows of the search as they have to be.
async fn rows_must_be(conn: &mut PgConnection, tales: &[Tale]) -> Vec<(Uuid, String, String)> {
    let mut rows = Vec::new();
    for tale in tales.iter().filter(|tale| tale.visible()) {
        let mut tags = tale.tags.clone();
        tags.sort_by_key(|(_, name)| slugify(name));
        let tags: Vec<String> = tags.into_iter().map(|(_, name)| name).collect();
        let doc: String = sqlx::query_scalar(
            "select (setweight(to_tsvector('simple', $1), 'A')
                  || setweight(to_tsvector('simple', $2), 'B')
                  || setweight(to_tsvector('simple', $3), 'C')
                  || setweight(to_tsvector('simple', $4), 'D'))::text",
        )
        .bind(words(&tale.title).join(" "))
        .bind(words(&tale.pen_name).join(" "))
        .bind(words(&tags.join(" ")).join(" "))
        .bind(words(&tale.synopsis).join(" "))
        .fetch_one(&mut *conn)
        .await
        .expect("a document");
        rows.push((tale.id, doc, words(&tale.title).join(" ")));
    }
    rows.sort();
    rows
}

#[tokio::test]
async fn job_repairs_and_writes_only_changes() {
    let every: Vec<Option<Duration>> = modules()
        .iter()
        .flat_map(|module| module.schedules)
        .filter(|schedule| schedule.kind == SEARCH_JOB)
        .map(|schedule| schedule.every)
        .collect();
    assert_eq!(every, [Some(Duration::from_secs(600))]);

    let mut random = Random::new();
    let world = World::new().await;
    let mut conn = world.conn().await;
    let tales = random_stories(&mut conn, &mut random).await;
    world.refresh().await;
    let expected = rows_must_be(&mut conn, &tales).await;
    let rows = "select story_id, doc::text, title_norm from catalog.story_search order by 1";
    let found: Vec<(Uuid, String, String)> = sqlx::query_as(rows)
        .fetch_all(&mut *conn)
        .await
        .expect("rows");
    assert_eq!(found.len(), expected.len());
    for (found, expected) in found.iter().zip(&expected) {
        assert_eq!(found, expected);
    }
    let wrong = "select count(*) from catalog.story_search r join catalog.stories s
                     on s.id = r.story_id
                 where r.last_chapter_at is distinct from s.last_chapter_at
                    or abs(r.popularity - ln(1 + s.list_reads) / ln(90001)) > 0.000000001";
    let wrong: i64 = sqlx::query_scalar(wrong)
        .fetch_one(&mut *conn)
        .await
        .expect("rows");
    assert_eq!(wrong, 0, "popularity or last chapter");

    // `xmin` is the transaction that wrote the row.
    let versions = "select story_id, xmin::text from catalog.story_search order by 1";
    let before: Vec<(Uuid, String)> = sqlx::query_as(versions)
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    world.refresh().await;
    let after: Vec<(Uuid, String)> = sqlx::query_as(versions)
        .fetch_all(&mut *conn)
        .await
        .unwrap();
    assert_eq!(after, before, "nothing has changed, but rows were written");

    // What changed without a row: a new title, a new pen name, a new chapter.
    let seen: Vec<&Tale> = tales.iter().filter(|tale| tale.visible()).collect();
    run(
        &mut conn,
        &format!(
            "update catalog.stories set title = 'Bạch Hổ', last_chapter_at = '2027-01-15 09:00Z'
                 where id = '{}';
             update catalog.author_profiles set pen_name = 'Thanh Xà' where pen_name = 'Mộc Lan'",
            seen[0].id
        ),
    )
    .await;
    world.refresh().await;
    assert_eq!(ids(&world.find("bach ho").await), [seen[0].id]);
    assert_eq!(ids(&world.find("thanh xa").await).len(), 50);
    assert_eq!(ids(&world.find("moc lan").await), [] as [Uuid; 0]);

    // Without any reads the popularity is 0, not a division by zero.
    let no_reads = "update catalog.story_counters set total_reads = 0";
    run(&mut conn, no_reads).await;
    world.refresh().await;
    let zero = "select bool_and(popularity = 0) from catalog.story_search";
    let zero: bool = sqlx::query_scalar(zero)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert!(zero);
}

/// The job meets a story that is being hidden: the row does not come back afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn job_does_not_show_what_is_being_hidden() {
    let world = World::new().await;
    let made = shelf(&world, &["Kiếm Tôn"]).await;
    let mut watch = world.conn().await;
    // The job has something to write.
    let change = "update catalog.stories set synopsis = 'Lời mới'";
    run(&mut watch, change).await;
    let mut hiding = world.t.db.pool().begin().await.expect("begin");
    let target = ContentRef::Story(story(made[0]));
    hide(&mut hiding, &moderator(), target, "x")
        .await
        .expect("hide");
    let done = Arc::new(AtomicBool::new(false));
    let (job, over) = (world.search_job(), done.clone());
    let job = tokio::spawn(async move {
        let good = job.await;
        over.store(true, Ordering::SeqCst);
        good
    });
    until_waiting(&mut watch, || done.load(Ordering::SeqCst)).await;
    hiding.commit().await.expect("commit");
    let good = tokio::time::timeout(Duration::from_secs(20), job).await;
    assert!(good.expect("the job hangs").expect("the job panics"));
    let rows: i64 = sqlx::query_scalar("select count(*) from catalog.story_search")
        .fetch_one(&mut *watch)
        .await
        .unwrap();
    assert_eq!(rows, 0, "the hidden story is in the search again");
}

/// The list of known words is at most 10 minutes old, and is not read for every question.
#[tokio::test]
async fn known_words_for_ten_minutes() {
    let world = World::new().await;
    shelf(&world, &["Kiếm Tôn"]).await;
    let corrected = async |text: &str, seconds: i64| {
        let found = world.try_at(ask(text), at(seconds)).await;
        found.expect("an answer").corrected
    };
    assert_eq!(corrected("kiem tonn", 0).await.as_deref(), Some("kiem ton"));
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Dạ Vũ").await;
    let mut tale = Tale::new(who, "Thần Long");
    tale.synopsis = "Phượng hoàng".to_owned();
    insert(&mut conn, &[tale.clone()]).await;
    drop(conn);
    world.refresh().await;
    // The story itself is found at once.
    assert_eq!(ids(&world.find("than long").await), [tale.id]);
    assert_eq!(corrected("than lomg", 599).await, None);
    assert_eq!(corrected("than lomg", 600).await.as_deref(), Some("than long"));
    assert_eq!(corrected("da vuu", 600).await.as_deref(), Some("da vu"));
    // Words of a synopsis are found, but nobody is corrected to them.
    assert_eq!(ids(&world.find("phuong hoang").await), [tale.id]);
    assert_eq!(corrected("phuong hoamg", 600).await, None);
}

#[tokio::test]
async fn suggest_entries_in_pages() {
    let world = World::new().await;
    let mut random = Random::new();
    let mut conn = world.conn().await;
    let mut tales = random_stories(&mut conn, &mut random).await;
    // So many that one page cannot hold them all.
    let who = author(&mut conn, "Mộc Lan").await;
    let more: Vec<Tale> = (0..600)
        .map(|n| Tale::new(who, &format!("Thêm {n}")))
        .collect();
    insert(&mut conn, &more).await;
    tales.extend(more);
    let mut visible: Vec<&Tale> = tales.iter().filter(|tale| tale.visible()).collect();
    visible.sort_by_key(|tale| tale.id);
    let (mut after, mut read) = (None, Vec::new());
    loop {
        let page = suggest_entries(&mut conn, after, 300).await;
        let page = page.expect("a page");
        assert!(page.len() <= 300);
        let Some(last) = page.last() else { break };
        after = Some(last.story_id);
        read.extend(page);
        assert!(read.len() <= visible.len(), "pages without an end");
    }
    assert_eq!(read.len(), visible.len());
    for (entry, tale) in read.iter().zip(visible) {
        assert_eq!(entry.story_id, story(tale.id));
        assert_eq!(entry.slug, format!("truyen-{}", tale.id));
        assert_eq!((&entry.title, &entry.pen_name), (&tale.title, &tale.pen_name));
        assert_eq!((entry.total_reads, &entry.cover), (tale.reads, &None));
    }
    // At most 1,000, whatever is asked for.
    let many = suggest_entries(&mut conn, None, u32::MAX).await;
    assert!(read.len() > 1_000);
    assert_eq!(many.expect("a page").len(), 1_000);
}

const LIMIT: Duration = Duration::from_millis(30);
/// Of the 50,000 stories a question may look at a part, never at all of them.
const MOST_BLOCKS: u64 = 15_000;

#[tokio::test]
async fn cost_at_50000_stories() {
    let mut random = Random::new();
    let syllables = syllables(&mut random);
    let long = syllables.iter().filter(|word| words(word)[0].len() > 2);
    let common: Vec<&str> = long.take(10).map(String::as_str).collect();
    let world = World::new().await;
    let mut conn = world.conn().await;
    let who = author(&mut conn, "Mộc Lan").await;
    let mut tales = Vec::new();
    for number in 0..50_000 {
        // One word in four of a title is one of ten: each stands in about 5,000 titles.
        let title: Vec<&str> = (0..4)
            .map(|_| {
                if random.below(4) == 0 {
                    *random.pick(&common)
                } else {
                    random.pick(&syllables).as_str()
                }
            })
            .collect();
        let synopsis: Vec<&str> = (0..16)
            .map(|_| random.pick(&syllables).as_str())
            .collect();
        let mut tale = Tale::new(who, &title.join(" "));
        if number % 20_000 == 0 {
            tale.title.push_str(" Xylon");
        }
        tale.synopsis = synopsis.join(" ");
        tale.reads = i64::try_from(random.below(1_000_000)).unwrap();
        tale.last = i64::try_from(random.below(5_000)).unwrap();
        tales.push(tale);
    }
    insert(&mut conn, &tales).await;
    world.refresh().await;
    for table in [
        "stories",
        "story_search",
        "story_counters",
        "author_profiles",
    ] {
        run(&mut conn, &format!("vacuum (analyze) catalog.{table}")).await;
    }
    // The list of words is there from now on.
    world.find("qqqq").await;

    let [a, b, c] = [common[0], common[1], common[2]];
    let three = format!("{a} {b} {c}");
    let rare = "xylon";
    for (name, question) in [("rare", rare), ("common", a), ("three", three.as_str())] {
        // A slow machine gets three attempts.
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let mut times = Vec::new();
            for _ in 0..40 {
                let start = Instant::now();
                let found = find_stories(&mut conn, ask(question), at(0)).await;
                times.push(start.elapsed());
                let some = found.is_ok_and(|found| !found.items.is_empty());
                assert!(some, "{question}");
            }
            times.sort();
            best = best.min(times[37]);
            if best <= LIMIT {
                break;
            }
        }
        println!("{name}: 95 of 100 within {best:?}");
        assert!(best <= LIMIT, "{name} word: {best:?}");
    }

    let (db, plans) = world.with_plans().await;
    let mut conn = db.acquire().await.expect("a connection");
    let typo = format!("{}x {b} {c}", words(a)[0]);
    let eight = common[..8].join(" ");
    let mut faults = Vec::new();
    for question in [
        rare, a, &three, &typo, &eight, "t", "n", "a b", "t n c", "th ng", "xqzw", "%", "&|",
    ] {
        for sort in [SortOrder::Relevance, SortOrder::Updated] {
            let mut query = ask(question);
            query.sort = sort;
            let found = find_stories(&mut conn, query, at(0)).await;
            assert!(found.is_ok(), "{question:?}");
            let cost = plans.taken();
            println!("{question:?} {sort:?}: {} blocks", cost.blocks);
            if cost.blocks > MOST_BLOCKS || !cost.whole.is_empty() {
                faults.push(format!("{question:?} {sort:?}: {cost:?}"));
            }
            let symbols = words(question).is_empty();
            assert_eq!(cost.blocks == 0, symbols, "{question:?}: {cost:?}");
        }
    }
    // A page of the entries for the suggestions costs the same wherever it begins.
    let mut ids: Vec<Uuid> = tales.iter().map(|tale| tale.id).collect();
    ids.sort();
    let mut costs = Vec::new();
    for after in [None, Some(story(ids[25_000])), Some(story(ids[48_000]))] {
        let page = suggest_entries(&mut conn, after, 1_000).await;
        assert_eq!(page.expect("a page").len(), 1_000);
        costs.push(plans.taken().blocks);
    }
    println!("pages of entries: {costs:?} blocks");
    assert!(costs[1].max(costs[2]) < costs[0] * 2 + 100, "{costs:?}");
    assert!(faults.is_empty(), "{faults:#?}");
}
