use kernel::{
    CacheTag, ChapterId, RankingKind, StoryId, char_len_between, is_valid_event_kind, normalize_vi,
    slugify,
};
use proptest::prelude::*;

fn vectors(name: &str) -> serde_json::Value {
    // include_str: cargo-mutants copies only backend/, so vectors must be
    // embedded at compile time, not read from the repo root at runtime.
    let raw = match name {
        "text.normalize_vi" => include_str!("../../../../testdata/vectors/text.normalize_vi.json"),
        "text.slugify" => include_str!("../../../../testdata/vectors/text.slugify.json"),
        "text.char_len" => include_str!("../../../../testdata/vectors/text.char_len.json"),
        "kernel.cache_tag" => include_str!("../../../../testdata/vectors/kernel.cache_tag.json"),
        "kernel.event_kind" => include_str!("../../../../testdata/vectors/kernel.event_kind.json"),
        other => panic!("unknown vectors {other}"),
    };
    serde_json::from_str(raw).unwrap()
}

#[test]
fn text_slug_vietnamese_examples() {
    let pairs = [
        ("Tiểu Thuyết Vô Cực", "tieu-thuyet-vo-cuc"),
        ("Đấu Phá Thương Khung!!", "dau-pha-thuong-khung"),
        ("đường đời", "duong-doi"),
        ("Người Ơi", "nguoi-oi"),
        ("Kiếm Lai Cửu Thiên", "kiem-lai-cuu-thien"),
        ("Hệ Thống Vô Địch 2026", "he-thong-vo-dich-2026"),
        ("Tổng Tài Bá Đạo 😀", "tong-tai-ba-dao"),
        ("  Ước   Mơ  ", "uoc-mo"),
        ("Chiến Thần Vô Song", "chien-than-vo-song"),
        ("Đế Vương Hồi Sinh", "de-vuong-hoi-sinh"),
        ("!!!", ""),
    ];
    for (input, expected) in pairs {
        assert_eq!(slugify(input), expected, "slugify({input:?})");
    }
}

#[test]
fn text_nfc_nfd_equal() {
    let composed = "Tiểu Thuyết";
    let decomposed = "Tie\u{0302}\u{0309}u Thuye\u{0302}\u{0301}t";
    assert_eq!(normalize_vi(composed), normalize_vi(decomposed));
    assert_eq!(slugify(composed), slugify(decomposed));
}

#[test]
fn text_slug_max_len_80() {
    let long = "vô cực ".repeat(40);
    let slug = slugify(&long);
    assert!(slug.len() <= 80, "{}", slug.len());
    assert!(!slug.ends_with('-'));
}

#[test]
fn text_char_len_counts_scalars() {
    assert!(char_len_between("Tiểu", 4, 4));
    assert!(!char_len_between("Tiểu", 5, 9));
    assert!(!char_len_between("Tiểu", 0, 3));
    assert!(char_len_between("", 0, 0));
}

#[test]
fn text_vectors_normalize_vi() {
    for case in vectors("text.normalize_vi")["cases"].as_array().unwrap() {
        assert_eq!(
            normalize_vi(case["input"].as_str().unwrap()),
            case["expected"].as_str().unwrap(),
            "case {}",
            case["name"]
        );
    }
}

#[test]
fn text_vectors_slugify() {
    for case in vectors("text.slugify")["cases"].as_array().unwrap() {
        assert_eq!(
            slugify(case["input"].as_str().unwrap()),
            case["expected"].as_str().unwrap(),
            "case {}",
            case["name"]
        );
    }
}

#[test]
fn text_vectors_char_len() {
    for case in vectors("text.char_len")["cases"].as_array().unwrap() {
        let n = usize::try_from(case["expected"].as_u64().unwrap()).unwrap();
        let input = case["input"].as_str().unwrap();
        assert!(char_len_between(input, n, n), "case {}", case["name"]);
        assert!(
            !char_len_between(input, n + 1, n + 1),
            "case {}",
            case["name"]
        );
    }
}

#[test]
fn cache_tag_roundtrip_all_variants() {
    let tags = [
        CacheTag::Story(StoryId::new()),
        CacheTag::Chapter(ChapterId::new()),
        CacheTag::StoryChapters(StoryId::new()),
        CacheTag::Genre(7),
        CacheTag::Tag(uuid::Uuid::now_v7()),
        CacheTag::Home,
        CacheTag::Rankings(RankingKind::Hot),
        CacheTag::Rankings(RankingKind::Weekly),
        CacheTag::Rankings(RankingKind::Monthly),
        CacheTag::Rankings(RankingKind::AllTime),
        CacheTag::Rankings(RankingKind::TopRated),
        CacheTag::Rankings(RankingKind::New),
        CacheTag::Latest,
        CacheTag::Announcement,
    ];
    for tag in tags {
        assert_eq!(CacheTag::parse(&tag.to_string()), Some(tag));
    }
    assert_eq!(CacheTag::Home.to_string(), "home");
    assert_eq!(CacheTag::Genre(7).to_string(), "genre:7");
    assert_eq!(
        CacheTag::Rankings(RankingKind::AllTime).to_string(),
        "rankings:all_time"
    );
}

#[test]
fn cache_tag_rejects_invalid() {
    for bad in [
        "",
        "story:",
        "story:nope",
        "genre:-1",
        "genre:abc",
        "rankings:daily",
        "homepage",
    ] {
        assert_eq!(CacheTag::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn cache_tag_patterns_listed() {
    let patterns = CacheTag::all_patterns();
    for expected in [
        "story:{uuid}",
        "chapter:{uuid}",
        "story-chapters:{uuid}",
        "genre:{id}",
        "tag:{uuid}",
        "home",
        "rankings:{kind}",
        "latest",
        "announcement",
    ] {
        assert!(patterns.contains(&expected), "missing {expected}");
    }
}

#[test]
fn cache_tag_vectors() {
    let v = vectors("kernel.cache_tag");
    for valid in v["valid"].as_array().unwrap() {
        let s = valid.as_str().unwrap();
        let tag = CacheTag::parse(s).unwrap_or_else(|| panic!("valid {s}"));
        assert_eq!(tag.to_string(), s);
    }
    for invalid in v["invalid"].as_array().unwrap() {
        assert_eq!(CacheTag::parse(invalid.as_str().unwrap()), None);
    }
}

#[test]
fn event_kind_format() {
    assert!(is_valid_event_kind("catalog.chapter_published.v1"));
    assert!(!is_valid_event_kind("ChapterPublished"));
    assert!(!is_valid_event_kind("catalog.x"));
}

#[test]
fn event_vectors_kind() {
    let v = vectors("kernel.event_kind");
    for valid in v["valid"].as_array().unwrap() {
        assert!(is_valid_event_kind(valid.as_str().unwrap()));
    }
    for invalid in v["invalid"].as_array().unwrap() {
        assert!(!is_valid_event_kind(invalid.as_str().unwrap()));
    }
}

proptest! {
    #[test]
    fn slugify_output_shape(s in ".*") {
        let slug = slugify(&s);
        prop_assert!(slug.len() <= 80);
        prop_assert!(
            slug.is_empty()
                || slug.split('-').all(|part| !part.is_empty()
                    && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())),
            "bad slug {slug:?} from {s:?}"
        );
    }
}
