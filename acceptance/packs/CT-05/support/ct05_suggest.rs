//! Acceptance tests for CT-05: `GET /search/suggest`.
//!
//! PROTECTED: a module branch must not change this file.

use std::cmp::Reverse;
use std::time::{Duration, Instant};

use kernel::normalize_vi;
use serde_json::{Value, json};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::site::{Site, Statements, escaped, get, run, until_waiting, waiting};

async fn slugs(site: &Site, q: &str) -> Vec<String> {
    let path = format!("/search/suggest?q={}", escaped(q));
    let page = site.ok(&path).await;
    let items = page["items"].as_array().expect("items");
    let slugs = items.iter().map(|item| item["slug"].as_str().unwrap());
    slugs.map(str::to_owned).collect()
}

fn slug(id: &Uuid) -> String {
    format!("truyen-{id}")
}

#[tokio::test]
async fn word_start() {
    let site = Site::new().await;
    let made = site
        .stories(&[
            ("Kiếm Tôn Vô Cực", 10),
            ("Tồn Tại", 900),
            ("Tôn Giả", 5),
            ("Đông Phương", 7),
            ("Ma-Đạo: Tổ Sư", 1),
        ])
        .await;
    let made: Vec<String> = made.iter().map(slug).collect();
    let [sword, exist, venerable, east, master] = [0, 1, 2, 3, 4].map(|n| made[n].as_str());
    for (q, expected) in [
        // The start of the title, then the reads; then the other word starts.
        ("ton", vec![exist, venerable, sword]),
        // The accents that were typed fit: before everything else.
        ("tôn", vec![venerable, sword, exist]),
        ("TÔN", vec![venerable, sword, exist]),
        ("to\u{302}n", vec![venerable, sword, exist]),
        ("tồn", vec![exist, venerable, sword]),
        ("kiem to", vec![sword]),
        ("  Kiếm   tô", vec![sword]),
        ("to", vec![exist, venerable, sword, master]),
        ("vo cuc", vec![sword]),
        ("đô", vec![east]),
        ("do", vec![east]),
        ("dao to", vec![master]),
        ("đạo, tổ", vec![master]),
        // The middle of a word, words with a gap, one error.
        ("iem", vec![]),
        ("on", vec![]),
        ("kiem vo", vec![]),
        ("kien", vec![]),
        ("moc lan", vec![]),
        // Fewer than two letters.
        ("t", vec![]),
        ("đ", vec![]),
        ("%", vec![]),
        ("&|!:*'", vec![]),
        ("\0\0\0", vec![]),
        ("\u{301}\u{309}", vec![]),
        ("t!", vec![]),
    ] {
        assert_eq!(slugs(&site, q).await, expected, "{q:?}");
    }
    let page = site.ok("/search/suggest?q=dong").await;
    let item = json!({"slug": east, "title": "Đông Phương", "penName": "Mộc Lan", "cover": null});
    assert_eq!(page, json!({"items": [item]}));
}

fn spoken(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect()
}

/// The suggestions, slow and simple. `title` and `q` are in the composed form.
fn reference(stories: &[(String, i64)], ids: &[Uuid], q: &str) -> Vec<String> {
    let typed = spoken(q).join(" ");
    let plain = normalize_vi(&typed);
    let mut found = Vec::new();
    for ((title, reads), id) in stories.iter().zip(ids) {
        let words = spoken(title);
        let fits = (0..words.len()).filter_map(|start| {
            let text = words[start..].join(" ");
            let accents = typed == plain || text.starts_with(&typed);
            let same = normalize_vi(&text).starts_with(&plain);
            same.then_some((!accents, start > 0))
        });
        if let Some(best) = fits.min() {
            found.push((best, Reverse(*reads), Reverse(*id)));
        }
    }
    found.sort();
    let best = found.iter().take(8).map(|(_, _, Reverse(id))| slug(id));
    best.collect()
}

/// 7,000 titles with few words, so that one beginning stands for far more than 5,000.
#[tokio::test]
async fn order_equals_the_reference() {
    const WORDS: [&str; 12] = [
        "Thần", "Thân", "Thiên", "Thiền", "Thế", "Thể", "Tôn", "Tồn", "Đạo", "Đao", "Kiếm", "Vô",
    ];
    let site = Site::new().await;
    // SplitMix64, with another seed for each run.
    let mut state = Uuid::now_v7().as_u64_pair().1;
    println!("seed {state}");
    let mut below = |end: usize| {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % end as u64).unwrap()
    };
    let mut stories = Vec::new();
    for _ in 0..7_000 {
        let count = 1 + below(4);
        let title: Vec<&str> = (0..count).map(|_| WORDS[below(WORDS.len())]).collect();
        let join = [" ", " ", "-", " – "][below(4)];
        stories.push((title.join(join), [0, 5, 5, 80, 9_000][below(5)]));
    }
    let rows: Vec<(&str, i64)> = stories.iter().map(|(t, r)| (t.as_str(), *r)).collect();
    let ids = site.stories(&rows).await;
    let mut questions: Vec<String> = ["th", "TH", "thầ", "thê", "to", "tồ", "đa", "da", "dạ", "vô"]
        .map(str::to_owned)
        .into();
    for _ in 0..150 {
        let count = 1 + below(2);
        let text: Vec<&str> = (0..count).map(|_| WORDS[below(WORDS.len())]).collect();
        let mut text = text.join(" ");
        if below(2) == 0 {
            text = normalize_vi(&text);
        }
        let length = text.chars().count();
        let length = 2 + below(length - 1);
        questions.push(text.chars().take(length).collect());
    }
    for q in questions {
        let expected = reference(&stories, &ids, &q);
        assert!(!expected.is_empty(), "{q:?}");
        assert_eq!(slugs(&site, &q).await, expected, "{q:?}");
    }
}

#[tokio::test]
async fn parameters() {
    let site = Site::new().await;
    let titles: Vec<String> = (0..12).map(|n| format!("Kiếm {n}")).collect();
    let titles: Vec<(&str, i64)> = titles.iter().map(|t| (t.as_str(), 0)).collect();
    let made = site.stories(&titles).await;
    let newest: Vec<String> = made.iter().rev().take(8).map(slug).collect();
    assert_eq!(slugs(&site, "ki").await, newest, "at most 8");
    let page = site.ok("/search/suggest?q=kiem&limit=3").await;
    assert_eq!(page["items"].as_array().unwrap().len(), 3);
    let (most, more) = ("a".repeat(100), "a".repeat(101));
    assert_eq!(slugs(&site, &most).await, [] as [String; 0]);
    for (query, fields) in [
        (String::new(), json!({"q": "required"})),
        ("q=+".to_owned(), json!({"q": "required"})),
        (format!("q={more}&limit=9"), json!({"limit": "too_large", "q": "too_long"})),
        ("q=a+b+c+d+e+f+g+h+i".to_owned(), json!({"q": "too_many_words"})),
        ("q=kiem&limit=0".to_owned(), json!({"limit": "too_small"})),
        ("q=kiem&limit=x".to_owned(), json!({"limit": "invalid"})),
    ] {
        let answer = site.get(&format!("/search/suggest?{query}")).await;
        assert_eq!(answer.status, 422, "{query}: {answer:?}");
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "catalog.bad_filter", "{query}");
        assert_eq!(error["fields"], fields, "{query}");
    }
}

/// A story that nobody may see any more is gone after 10 minutes at the latest, also when
/// nobody asked in between.
#[tokio::test]
async fn hidden_story_is_gone() {
    let site = Site::new().await;
    let made = site.stories(&[("Kiếm Tôn", 5), ("Kiếm Ma", 1)]).await;
    let both: Vec<String> = made.iter().map(slug).collect();
    assert_eq!(slugs(&site, "kiem").await, both);
    let mut conn = site.own_conn().await;
    let hide = "update catalog.stories set review_state = 'hidden' where title = 'Kiếm Tôn'";
    run(&mut conn, hide).await;
    site.later(600);
    assert_eq!(slugs(&site, "kiem").await, both[1..]);
    assert_eq!(slugs(&site, "ton").await, [] as [String; 0]);
}

/// The list in memory: built once, renewed beside the old one, no question to the database.
#[tokio::test]
async fn renewed_beside_the_old_one() {
    let site = Site::new().await;
    let old = site.stories(&[("Kiếm Tôn", 5)]).await;
    let old: Vec<String> = old.iter().map(slug).collect();
    let statements = Statements::listen();
    // The first list opens the connections, the second one is counted.
    assert_eq!(slugs(&site, "kiem").await, old);
    discovery::api::testing::clear_suggestions();
    statements.taken();
    assert_eq!(slugs(&site, "kiem").await, old);
    let one = statements.taken();
    assert!(one > 0, "no statement is reported");
    discovery::api::testing::clear_suggestions();
    let mut all = JoinSet::new();
    for q in ["ki", "kie", "kiem", "to", "ton", "kiem to"] {
        let path = format!("/search/suggest?q={}", escaped(q));
        all.spawn(get(site.app.clone(), path));
    }
    for answer in all.join_all().await {
        assert_eq!(answer.json()["items"][0]["slug"], old[0], "{answer:?}");
    }
    assert_eq!(statements.taken(), one, "six questions at once, one list");

    let new = site.stories(&[("Kiếm Ma", 1)]).await;
    site.later(539);
    statements.taken();
    for q in ["kiem", "ton", "qq", "kiếm tôn"] {
        slugs(&site, q).await;
    }
    assert_eq!(statements.taken(), 0, "a question reads the database");
    assert_eq!(slugs(&site, "kiem").await, old);

    // While the new list is held up, every question is answered from the old one.
    let mut lock = site.own_conn().await;
    let mut watch = site.own_conn().await;
    let hold = "begin; lock table catalog.stories in access exclusive mode";
    run(&mut lock, hold).await;
    site.later(1);
    for _ in 0..20 {
        assert_eq!(slugs(&site, "kiem").await, old);
    }
    until_waiting(&mut watch, 1).await;
    site.later(59);
    assert_eq!(slugs(&site, "ton").await, old);
    assert_eq!(waiting(&mut watch).await, 1, "one renewal at a time");
    run(&mut lock, "rollback").await;
    let deadline = Instant::now() + Duration::from_secs(20);
    while slugs(&site, "kiem").await.len() < 2 {
        assert!(Instant::now() < deadline, "the new list never comes");
        // pack-lint: allow-sleep asks again until the deadline above
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(slugs(&site, "ma").await, [slug(&new[0])]);
}

/// The memory of this process that is really in use, in bytes.
fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("Linux");
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    let kilobytes = line.expect("VmRSS").trim().trim_end_matches(" kB");
    kilobytes.parse::<u64>().expect("a number") * 1_024
}

#[tokio::test]
async fn fifty_thousand_titles() {
    let site = Site::new().await;
    let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        |root| std::path::PathBuf::from(root).join("backend"),
    );
    let file = root.join("crates/modules/catalog/data/vi_syllables.txt");
    let file = std::fs::read_to_string(&file).expect("the syllables");
    let syllables: Vec<&str> = file.split_whitespace().collect();
    // 7,919 and the other primes walk through the syllables in a mixed order.
    let word = |n: usize| syllables[n % syllables.len()];
    for part in 0..10 {
        let titles: Vec<String> = (0..5_000)
            .map(|n| part * 5_000 + n)
            .map(|n| [n * 7_919, n * 104_729 + 1, n / 3, n * 31, n * 17])
            .map(|numbers| numbers.map(word).join(" "))
            .collect();
        let rows = titles.iter().zip(0_i64..);
        let rows: Vec<(&str, i64)> = rows.map(|(t, n)| (t.as_str(), n * 37 % 9_973)).collect();
        site.stories(&rows).await;
    }
    site.get("/search/suggest?q=t").await;
    let before = memory();
    let answer = site.ok("/search/suggest?q=ki").await;
    assert_eq!(answer["items"].as_array().unwrap().len(), 8);
    let grown = memory().saturating_sub(before);
    println!("the list: {grown} bytes");
    assert!(grown < 28_000_000, "{grown} bytes");

    let mut best = Duration::MAX;
    for attempt in 0..3 {
        let mut times = Vec::new();
        for n in 0..1_000 {
            let text = [n * 13 + attempt, n * 7].map(word).join(" ");
            let length = 2 + n % 6;
            let q: String = text.chars().take(length).collect();
            let path = format!("/search/suggest?q={}", escaped(&q));
            let start = Instant::now();
            let answer = site.get(&path).await;
            times.push(start.elapsed());
            assert_eq!(answer.status, 200, "{q:?}");
        }
        times.sort();
        best = best.min(times[989]);
        if best < Duration::from_millis(1) {
            break;
        }
    }
    println!("99 of 100 within {best:?}");
    assert!(best < Duration::from_millis(1), "{best:?}");
    let empty: Value = site.ok("/search/suggest?q=zzzz").await;
    assert_eq!(empty, json!({"items": []}));
}
