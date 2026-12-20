//! Acceptance tests for M0-28 (kernel: text helpers, CacheTag, Event trait).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must
//! not change this file. CI installs it from `acceptance/packs/M0-28/` and
//! checks that every test below runs and passes (none skipped or missing).
//!
//! Required in `backend/crates/kernel/Cargo.toml` [dev-dependencies]:
//! proptest, serde (derive), serde_json, unicode-normalization, uuid.
#![allow(clippy::pedantic)]

use std::path::PathBuf;

fn vectors(name: &str) -> serde_json::Value {
    let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    );
    let path = root.join("testdata/vectors").join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("vector file is valid JSON")
}

fn str_list(v: &serde_json::Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("vector key {key} missing"))
        .iter()
        .map(|x| x.as_str().expect("string").to_owned())
        .collect()
}

mod text {
    use super::vectors;
    use kernel::{char_len_between, normalize_vi, slugify};
    use proptest::prelude::*;
    use unicode_normalization::UnicodeNormalization;

    /// The slug rule, written independently from the implementation:
    /// every run outside [a-z0-9] becomes one '-', trim '-', keep 80 chars,
    /// trim trailing '-'. Applied to the output of `normalize_vi`.
    fn reference_slug(normalized: &str) -> String {
        let mut out = String::new();
        let mut pending_dash = false;
        for c in normalized.chars() {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                if pending_dash && !out.is_empty() {
                    out.push('-');
                }
                pending_dash = false;
                out.push(c);
            } else {
                pending_dash = true;
            }
        }
        let mut cut: String = out.chars().take(80).collect();
        while cut.ends_with('-') {
            cut.pop();
        }
        cut
    }

    fn is_slug_shape(s: &str) -> bool {
        s.is_empty()
            || (!s.starts_with('-')
                && !s.ends_with('-')
                && !s.contains("--")
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
    }

    #[test]
    fn slug_vietnamese_examples() {
        let cases = [
            ("Tiểu Thuyết Vô Cực", "tieu-thuyet-vo-cuc"),
            ("Đấu Phá Thương Khung!!", "dau-pha-thuong-khung"),
            ("Người Ở Lại", "nguoi-o-lai"),
            ("Ơn Nghĩa Sinh Thành", "on-nghia-sinh-thanh"),
            ("Thiên Hạ Đệ Nhất", "thien-ha-de-nhat"),
            ("Chương 12: Trở về", "chuong-12-tro-ve"),
            ("Hôm nay 😀 trời đẹp", "hom-nay-troi-dep"),
            ("  --Xin chào--  ", "xin-chao"),
            ("Ỷ Thiên Đồ Long Ký", "y-thien-do-long-ky"),
            ("Quỷ Bí Chi Chủ", "quy-bi-chi-chu"),
            ("Ánh Trăng 2024", "anh-trang-2024"),
            ("Đồ Đệ Của Ta Đều Là Đại Lão", "do-de-cua-ta-deu-la-dai-lao"),
            ("C++ & Rust", "c-rust"),
            ("ĐƯỜNG ĐẾN VƯỜN", "duong-den-vuon"),
            ("!!!", ""),
            ("", ""),
        ];
        for (input, want) in cases {
            assert_eq!(slugify(input), want, "slugify({input:?})");
        }
    }

    #[test]
    fn nfc_nfd_equal() {
        // "Tiểu Đường" written precomposed and fully decomposed.
        let composed = "Ti\u{1EC3}u \u{0110}\u{01B0}\u{1EDD}ng";
        let decomposed: String = composed.nfd().collect();
        assert_ne!(composed, decomposed, "test input must really differ");
        assert_eq!(normalize_vi(composed), "tieu duong");
        assert_eq!(normalize_vi(&decomposed), "tieu duong");
        assert_eq!(slugify(&decomposed), "tieu-duong");
        assert!(
            char_len_between(&decomposed, 10, 10),
            "decomposed input counts after NFC"
        );
    }

    #[test]
    fn slug_max_len_80() {
        assert_eq!(slugify(&"a".repeat(200)), "a".repeat(80));
        assert_eq!(slugify(&"đ".repeat(100)), "d".repeat(80));
        // "abcdefghi-" x 8 = 80 chars ending in '-': must be cut to 79.
        let s = slugify(&"abcdefghi ".repeat(20));
        assert_eq!(s.len(), 79);
        assert!(s.ends_with('i'));
        // A cut inside a word keeps exactly 80.
        let long_words = slugify(&"Thượng Đế ".repeat(30));
        assert!(long_words.len() <= 80 && !long_words.ends_with('-'));
        assert_eq!(
            long_words,
            reference_slug(&normalize_vi(&"Thượng Đế ".repeat(30)))
        );
    }

    #[test]
    fn char_len_counts_scalars() {
        assert!(char_len_between("Tiểu", 4, 4));
        let decomposed: String = "Tiểu".nfd().collect();
        assert!(decomposed.chars().count() > 4);
        assert!(char_len_between(&decomposed, 4, 4));
        assert!(char_len_between("😀", 1, 1));
        assert!(char_len_between("", 0, 0));
        assert!(char_len_between("abc", 3, 3));
        assert!(char_len_between("abc", 1, 3));
        assert!(char_len_between("abc", 3, 10));
        assert!(!char_len_between("abc", 4, 10));
        assert!(!char_len_between("abc", 0, 2));
        assert!(!char_len_between("abc", 5, 1), "empty range never matches");
    }

    #[test]
    fn vectors_normalize_vi() {
        let v = vectors("text.normalize_vi.json");
        let cases = v["cases"].as_array().expect("cases");
        assert!(cases.len() >= 10);
        for c in cases {
            let input = c["input"].as_str().unwrap();
            assert_eq!(
                normalize_vi(input),
                c["expected"].as_str().unwrap(),
                "case {}",
                c["name"]
            );
        }
    }

    #[test]
    fn vectors_slugify() {
        let v = vectors("text.slugify.json");
        let cases = v["cases"].as_array().expect("cases");
        assert!(cases.len() >= 10);
        for c in cases {
            let input = c["input"].as_str().unwrap();
            assert_eq!(
                slugify(input),
                c["expected"].as_str().unwrap(),
                "case {}",
                c["name"]
            );
        }
    }

    #[test]
    fn vectors_char_len() {
        let v = vectors("text.char_len.json");
        let cases = v["cases"].as_array().expect("cases");
        assert!(cases.len() >= 10);
        for c in cases {
            let input = c["input"].as_str().unwrap();
            let n = usize::try_from(c["expected"].as_u64().unwrap()).unwrap();
            assert!(
                char_len_between(input, n, n),
                "case {} exact {n}",
                c["name"]
            );
            assert!(
                !char_len_between(input, n + 1, n + 1),
                "case {} not {}",
                c["name"],
                n + 1
            );
            if n > 0 {
                assert!(
                    !char_len_between(input, 0, n - 1),
                    "case {} not <= {}",
                    c["name"],
                    n - 1
                );
            }
        }
    }

    /// Vietnamese-heavy alphabet, both cases, plus combining marks, so the
    /// generated strings exercise NFC/NFD and every tone/vowel mark.
    fn vi_text() -> impl Strategy<Value = String> {
        let alphabet: Vec<char> = concat!(
            "aăâbcdđeêghiklmnoôơpqrstuưvxyAĂÂBCDĐEÊGHIKLMNOÔƠPQRSTUƯVXY0123456789",
            "áàảãạấầẩẫậắằẳẵặéèẻẽẹếềểễệíìỉĩịóòỏõọốồổỗộớờởỡợúùủũụứừửữựýỳỷỹỵ",
            "ÁÀẢÃẠẤẦẨẪẬẮẰẲẴẶÉÈẺẼẸẾỀỂỄỆÍÌỈĨỊÓÒỎÕỌỐỒỔỖỘỚỜỞỠỢÚÙỦŨỤỨỪỬỮỰÝỲỶỸỴ",
            "     .,!?:-_'\"()😀",
            "\u{0300}\u{0301}\u{0303}\u{0309}\u{0323}\u{0302}\u{0306}\u{031B}"
        )
        .chars()
        .collect();
        proptest::collection::vec(proptest::sample::select(alphabet), 0..120)
            .prop_map(|v| v.into_iter().collect())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn prop_slug_shape(s in any::<String>()) {
            let slug = slugify(&s);
            prop_assert!(is_slug_shape(&slug), "bad slug {slug:?} from {s:?}");
            prop_assert!(slug.len() <= 80);
            prop_assert_eq!(slugify(&slug), slug.clone(), "slugify is idempotent");
        }

        #[test]
        fn prop_slug_matches_rule(s in vi_text()) {
            prop_assert_eq!(slugify(&s), reference_slug(&normalize_vi(&s)));
        }

        #[test]
        fn prop_normalize_idempotent_and_nfd_invariant(s in vi_text()) {
            let n = normalize_vi(&s);
            prop_assert_eq!(normalize_vi(&n), n.clone());
            let nfd: String = s.nfd().collect();
            prop_assert_eq!(normalize_vi(&nfd), n.clone());
            prop_assert!(!n.starts_with(' ') && !n.ends_with(' ') && !n.contains("  "));
            prop_assert!(!n.chars().any(|c| c.is_uppercase() || c == 'đ'));
            prop_assert!(n.nfd().all(|c| !('\u{0300}'..='\u{036F}').contains(&c)), "marks left in {n:?}");
        }

        #[test]
        fn prop_char_len_exact(s in any::<String>()) {
            let n = s.nfc().count();
            prop_assert!(char_len_between(&s, n, n));
            prop_assert!(char_len_between(&s, 0, n));
            prop_assert!(!char_len_between(&s, n + 1, usize::MAX));
            if n > 0 {
                prop_assert!(!char_len_between(&s, 0, n - 1));
            }
        }
    }

    /// Resource budget (ADR-048): text helpers run on every title, search
    /// query and import. They must be linear: 8x the input may cost at most
    /// 24x the time (quadratic would be ~64x). Best of 5 to resist noise.
    #[test]
    fn budget_slugify_linear_time() {
        fn best_of_5(input: &str) -> u128 {
            (0..5)
                .map(|_| {
                    let t = std::time::Instant::now();
                    std::hint::black_box(slugify(std::hint::black_box(input)));
                    std::hint::black_box(normalize_vi(std::hint::black_box(input)));
                    t.elapsed().as_nanos()
                })
                .min()
                .unwrap()
                .max(1)
        }
        let unit = "Đấu Phá Thương Khung, chương 12! ";
        let small = unit.repeat(1_000);
        let large = unit.repeat(8_000);
        let (ts, tl) = (best_of_5(&small), best_of_5(&large));
        assert!(tl <= ts * 24, "not linear: {ts} ns for 1x, {tl} ns for 8x");
    }
}

mod cache_tag {
    use super::str_list;
    use kernel::{CacheTag, ChapterId, RankingKind, StoryId};
    use proptest::prelude::*;
    use uuid::Uuid;

    const U: &str = "0190f1a2-3b4c-7d5e-8f60-718293a4b5c6";

    fn uuid() -> Uuid {
        Uuid::parse_str(U).unwrap()
    }

    #[test]
    fn roundtrip_all_variants() {
        let u = uuid();
        let cases: [(CacheTag, String); 16] = [
            (CacheTag::Story(StoryId::from_uuid(u)), format!("story:{U}")),
            (
                CacheTag::Chapter(ChapterId::from_uuid(u)),
                format!("chapter:{U}"),
            ),
            (
                CacheTag::StoryChapters(StoryId::from_uuid(u)),
                format!("story-chapters:{U}"),
            ),
            (CacheTag::Genre(1), "genre:1".into()),
            (CacheTag::Genre(7), "genre:7".into()),
            (CacheTag::Genre(i16::MAX), "genre:32767".into()),
            (CacheTag::Tag(u), format!("tag:{U}")),
            (CacheTag::Home, "home".into()),
            (CacheTag::Rankings(RankingKind::Hot), "rankings:hot".into()),
            (
                CacheTag::Rankings(RankingKind::Weekly),
                "rankings:weekly".into(),
            ),
            (
                CacheTag::Rankings(RankingKind::Monthly),
                "rankings:monthly".into(),
            ),
            (
                CacheTag::Rankings(RankingKind::AllTime),
                "rankings:all_time".into(),
            ),
            (
                CacheTag::Rankings(RankingKind::TopRated),
                "rankings:top_rated".into(),
            ),
            (CacheTag::Rankings(RankingKind::New), "rankings:new".into()),
            (CacheTag::Latest, "latest".into()),
            (CacheTag::Announcement, "announcement".into()),
        ];
        for (tag, want) in cases {
            assert_eq!(tag.to_string(), want);
            let parsed =
                CacheTag::parse(&want).unwrap_or_else(|| panic!("parse({want:?}) is None"));
            assert_eq!(parsed.to_string(), want, "round trip of {want:?}");
        }
    }

    #[test]
    fn rejects_invalid() {
        let bad = [
            "",
            "story",
            "story:",
            "story:not-a-uuid",
            "Story:0190f1a2-3b4c-7d5e-8f60-718293a4b5c6",
            "STORY:0190f1a2-3b4c-7d5e-8f60-718293a4b5c6",
            " story:0190f1a2-3b4c-7d5e-8f60-718293a4b5c6",
            "story:0190f1a2-3b4c-7d5e-8f60-718293a4b5c6 ",
            // canonical form only: no upper-case, braced, URN or simple uuids
            "story:0190F1A2-3B4C-7D5E-8F60-718293A4B5C6",
            "story:{0190f1a2-3b4c-7d5e-8f60-718293a4b5c6}",
            "story:urn:uuid:0190f1a2-3b4c-7d5e-8f60-718293a4b5c6",
            "story:0190f1a23b4c7d5e8f60718293a4b5c6",
            "chapter:0190f1a2-3b4c-7d5e-8f60-718293a4b5c6:x",
            "story-chapters:",
            "genre:",
            "genre:-1",
            "genre:+7",
            "genre:07",
            "genre:32768",
            "genre:abc",
            "tag:7",
            "home ",
            "homepage",
            "Home",
            "rankings",
            "rankings:",
            "rankings:daily",
            "rankings:Hot",
            "rankings:all-time",
            "latest:1",
            "announcements",
        ];
        for s in bad {
            assert!(CacheTag::parse(s).is_none(), "parse({s:?}) must be None");
        }
    }

    #[test]
    fn patterns_listed() {
        let mut got: Vec<&str> = CacheTag::all_patterns().to_vec();
        got.sort_unstable();
        let mut want = [
            "story:{uuid}",
            "chapter:{uuid}",
            "story-chapters:{uuid}",
            "genre:{id}",
            "tag:{uuid}",
            "home",
            "rankings:{kind}",
            "latest",
            "announcement",
        ];
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[test]
    fn vectors() {
        let v = super::vectors("kernel.cache_tag.json");
        for s in str_list(&v, "valid") {
            let t = CacheTag::parse(&s).unwrap_or_else(|| panic!("valid vector {s:?} rejected"));
            assert_eq!(t.to_string(), s);
        }
        for s in str_list(&v, "invalid") {
            assert!(
                CacheTag::parse(&s).is_none(),
                "invalid vector {s:?} accepted"
            );
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// parse accepts only the canonical form: Some(t) implies t prints as the input.
        #[test]
        fn prop_parse_is_canonical(s in prop_oneof![
            any::<String>(),
            "(story|chapter|story-chapters|tag|genre|rankings):[0-9a-fA-F{}:+-]{0,40}",
            "(home|latest|announcement)[ a-z]{0,3}",
        ]) {
            if let Some(t) = CacheTag::parse(&s) {
                prop_assert_eq!(t.to_string(), s);
            }
        }

        #[test]
        fn prop_story_roundtrip(bytes in any::<[u8; 16]>(), g in 1i16..=i16::MAX) {
            let u = Uuid::from_bytes(bytes);
            for t in [
                CacheTag::Story(StoryId::from_uuid(u)),
                CacheTag::Chapter(ChapterId::from_uuid(u)),
                CacheTag::StoryChapters(StoryId::from_uuid(u)),
                CacheTag::Tag(u),
                CacheTag::Genre(g),
            ] {
                let s = t.to_string();
                let back = CacheTag::parse(&s);
                prop_assert!(back.is_some(), "{} did not parse", s);
                prop_assert_eq!(back.unwrap().to_string(), s);
            }
        }
    }
}

mod event {
    use super::{str_list, vectors};
    use kernel::{Event, is_valid_event_kind};
    use proptest::prelude::*;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct ChapterPublished {
        chapter: String,
    }

    impl Event for ChapterPublished {
        const KIND: &'static str = "catalog.chapter_published.v1";
    }

    fn assert_event<E: Event>() -> &'static str {
        E::KIND
    }

    #[test]
    fn kind_format() {
        let e = ChapterPublished {
            chapter: "c1".into(),
        };
        let json = serde_json::to_string(&e).unwrap();
        let back: ChapterPublished = serde_json::from_str(&json).unwrap();
        assert_eq!(back.chapter, "c1");
        assert!(is_valid_event_kind(assert_event::<ChapterPublished>()));
        assert!(is_valid_event_kind("catalog.chapter_published.v1"));
        assert!(is_valid_event_kind("stats.read_counted.v12"));
        for bad in [
            "ChapterPublished",
            "catalog.x",
            "catalog.chapter_published",
            "catalog.chapter_published.v",
            "catalog.chapter_published.V1",
            "catalog.chapter_published.v1 ",
            " catalog.chapter_published.v1",
            "catalog.chapter_published.v1.extra",
            "catalog.chapter-published.v1",
            "catalog.chapter published.v1",
            "catalog.chápter.v1",
            "catalog..v1",
            ".x.v1",
            "catalog.x.v-1",
            "catalog.x.v1a",
            "",
        ] {
            assert!(!is_valid_event_kind(bad), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn vectors_kind() {
        let v = vectors("kernel.event_kind.json");
        for s in str_list(&v, "valid") {
            assert!(is_valid_event_kind(&s), "valid vector {s:?} rejected");
        }
        for s in str_list(&v, "invalid") {
            assert!(!is_valid_event_kind(&s), "invalid vector {s:?} accepted");
        }
    }

    fn reference_kind(s: &str) -> bool {
        let parts: Vec<&str> = s.split('.').collect();
        let word = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        parts.len() == 3
            && word(parts[0])
            && word(parts[1])
            && parts[2].len() >= 2
            && parts[2].starts_with('v')
            && parts[2][1..].chars().all(|c| c.is_ascii_digit())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn prop_kind_regex(s in prop_oneof![
            "[a-z_]{1,12}\\.[a-z_]{1,12}\\.v[0-9]{1,4}",
            "[a-zA-Z_.0-9 -]{0,30}",
            any::<String>(),
        ]) {
            prop_assert_eq!(is_valid_event_kind(&s), reference_kind(&s), "kind {:?}", s);
        }
    }
}
