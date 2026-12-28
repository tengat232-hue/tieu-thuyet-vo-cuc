//! Acceptance tests for CN-01 (text rules of the whole site, #305).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-01/` and checks
//! that every test below runs and passes.
#![allow(clippy::pedantic)]

use std::collections::BTreeSet;

use kernel::text::{clean_line, clean_pen_name, clean_text};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

const DIRECTION: &[(u32, u32)] = &[
    (0x061C, 0x061C),
    (0x200E, 0x200F),
    (0x202A, 0x202E),
    (0x2066, 0x2069),
];
const INVISIBLE: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x034F, 0x034F),
    (0x115F, 0x1160),
    (0x180E, 0x180E),
    (0x200B, 0x200D),
    (0x2060, 0x2064),
    (0x3164, 0x3164),
    (0xFEFF, 0xFEFF),
    (0xFFA0, 0xFFA0),
    (0xFFF9, 0xFFFB),
    (0xE0000, 0xE007F),
];
const PRIVATE: &[(u32, u32)] = &[(0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x10_0000, 0x10_FFFD)];

fn within(c: char, ranges: &[(u32, u32)]) -> bool {
    ranges
        .iter()
        .any(|(from, to)| (*from..=*to).contains(&(c as u32)))
}

/// Refused in every field, by the text of the spec.
fn refused_everywhere(c: char) -> bool {
    let n = c as u32;
    let noncharacter = (0xFDD0..=0xFDEF).contains(&n) || n & 0xFFFE == 0xFFFE;
    c.is_control() || noncharacter || within(c, DIRECTION) || within(c, PRIVATE)
}

/// Every letter that a pen name may hold, built from the alphabet and the five tones.
fn pen_name_characters() -> BTreeSet<char> {
    let mut out: BTreeSet<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9').collect();
    out.extend(" -.'’đĐ".chars());
    for vowel in "aăâeêioôơuưyAĂÂEÊIOÔƠUƯY".chars() {
        out.insert(vowel);
        for tone in ['\u{300}', '\u{301}', '\u{303}', '\u{309}', '\u{323}'] {
            let composed: Vec<char> = [vowel, tone].iter().copied().nfc().collect();
            assert_eq!(composed.len(), 1, "{vowel} with U+{:04X}", tone as u32);
            out.insert(composed[0]);
        }
    }
    assert_eq!(out.len(), 26 * 2 + 10 + 5 + 2 + 6 * 2 + 12 * 5 * 2);
    out
}

mod text {
    use super::*;

    fn key(name: &str) -> String {
        clean_pen_name(name)
            .unwrap_or_else(|e| panic!("{name:?} is a good name: {e:?}"))
            .key
    }

    #[test]
    fn lookalike_names() {
        // Too similar to "Mộc Lan": the same key.
        let real = clean_pen_name("Mộc Lan").expect("a good name");
        assert_eq!(real.shown, "Mộc Lan");
        for twin in [
            "Moc Lan",
            "MỘC LAN",
            "Mộc-Lan",
            "M0c Lan",
            "  Mộc Lan ",
            "Mô.c L'an",
        ] {
            assert_eq!(key(twin), real.key, "{twin:?}");
        }
        assert_eq!(key("Vô Cực 1"), key("Vô Cực l"));
        assert_eq!(key("Vô Cực I"), key("Vô Cực l"));
        assert_eq!(key("Mai"), key("Mal"), "the known price of the rule");
        for other in ["Mộc Lam", "Mộc Lan 2", "Lan Mộc", "Mộc"] {
            assert_ne!(key(other), real.key, "{other:?}");
        }

        // Not a pen name at all.
        for bad in [
            "Mộc\u{200B} Lan",
            "Mộc\u{2060} Lan",
            "Mộc\u{AD} Lan",
            "Mộc\u{202E} Lan",
            "Mộc\u{2066} Lan",
            "M\u{43E}c Lan",
            "Ｍộｃ Ｌａｎ",
            "Mộc  Lan",
            "Mộc\u{A0}Lan",
            "Mộc\nLan",
            "Mộc Lan 😀",
            "<b>Lan</b>",
            "- . '",
            "   ",
            "",
        ] {
            let got = clean_pen_name(bad);
            assert!(got.is_err(), "{bad:?} became {:?}", got.map(|n| n.shown));
        }

        // Common names pass, and it does not matter how the accents are stored.
        for name in ["Nguyễn Thị Ánh Ngọc", "O'Neil", "O’Neil", "Đường 12"] {
            let decomposed: String = name.nfd().collect();
            let (a, b) = (clean_pen_name(name), clean_pen_name(&decomposed));
            let (a, b) = (a.expect("a good name"), b.expect("a good name"));
            assert_eq!((a.shown.as_str(), b.shown.as_str()), (name, name));
            assert_eq!(a.key, b.key, "{name}");
        }
        assert_eq!(key("Nguyễn Thị Ánh Ngọc"), "nguyenthlanhngoc");
        assert_eq!(key("Đường 10"), "duonglo");

        every_character();
        marks_and_lengths();
    }

    /// Each character of Unicode once, between two letters, in all three functions.
    fn every_character() {
        let letters = pen_name_characters();
        for c in (0..=0x10_FFFF).filter_map(char::from_u32) {
            let shown = format!("U+{:04X}", c as u32);
            let raw = format!("a{c}b");
            let nfc: String = raw.nfc().collect();

            let good_name = nfc.chars().all(|x| letters.contains(&x));
            match clean_pen_name(&raw) {
                Ok(name) => {
                    assert!(good_name, "{shown} in a pen name");
                    assert_eq!(name.shown, nfc, "{shown}");
                    let plain = |k: char| matches!(k, 'a'..='h' | 'j'..='z' | '2'..='9');
                    assert!(name.key.chars().all(plain), "{shown}: key {}", name.key);
                }
                Err(e) => assert!(!good_name, "{shown} belongs into a pen name: {e:?}"),
            }

            let everywhere = nfc.chars().any(refused_everywhere);
            let line_break = matches!(c, '\u{2028}' | '\u{2029}');
            let good_line =
                !everywhere && !line_break && !nfc.chars().any(|x| within(x, INVISIBLE));
            match clean_line(&raw, 1..=9) {
                Ok(line) => assert!(good_line && line == nfc, "{shown} in a line: {line:?}"),
                Err(e) => assert!(!good_line, "{shown} belongs into a line: {e:?}"),
            }

            // Line breaks have their own cases below; the two separators are left open.
            if line_break || matches!(c, '\n' | '\r') {
                continue;
            }
            match clean_text(&raw, 1..=9) {
                Ok(text) => assert!(!everywhere && text == nfc, "{shown} in a text: {text:?}"),
                Err(e) => assert!(everywhere, "{shown} belongs into a text: {e:?}"),
            }
        }
    }

    fn marks_and_lengths() {
        // A family is four people joined by U+200D: good in a text, not in a line.
        let family = "Cả nhà 👨\u{200D}👩\u{200D}👧\u{200D}👦";
        assert_eq!(clean_text(family, 1..=50).unwrap(), family);
        assert!(clean_line(family, 1..=50).is_err());
        assert_eq!(clean_line("Kiếm 😀 ❤️", 1..=50).unwrap(), "Kiếm 😀 ❤️");

        // Three marks in a row are enough for every language, more only cover other lines.
        let marked = |n: usize| format!("x{}y", "\u{301}".repeat(n));
        assert!(is_combining_mark('\u{301}'));
        assert_eq!(clean_line(&marked(3), 1..=50).unwrap(), marked(3));
        assert_eq!(clean_text(&marked(3), 1..=50).unwrap(), marked(3));
        assert!(clean_line(&marked(4), 1..=50).is_err());
        assert!(clean_text(&marked(4), 1..=50).is_err());
        let apart = marked(3).repeat(2);
        assert_eq!(clean_line(&apart, 1..=50).unwrap(), apart, "not in a row");

        // Line breaks: one form, only in a text.
        assert_eq!(
            clean_text("a\r\nb\rc\n\nd", 1..=50).unwrap(),
            "a\nb\nc\n\nd"
        );
        assert_eq!(clean_text("\r\n a \n", 1..=50).unwrap(), "a");
        for bad in ["a\nb", "a\rb", "a\tb"] {
            assert!(clean_line(bad, 1..=50).is_err(), "{bad:?}");
        }
        assert_eq!(clean_line(" \n a b \t", 1..=50).unwrap(), "a b");

        // Lengths count characters of the cleaned text, both ends included.
        let word = "ệ".repeat(40);
        let decomposed: String = word.nfd().collect();
        assert_eq!(decomposed.chars().count(), 120);
        let padded = format!("  {decomposed}  ");
        for clean in [clean_line, clean_text] {
            assert_eq!(clean(&padded, 1..=40).unwrap(), word);
            assert_eq!(clean(&padded, 40..=41).unwrap(), word);
            assert!(clean(&padded, 1..=39).is_err());
            assert!(clean(&padded, 41..=50).is_err());
            assert!(clean(" \n ", 1..=9).is_err());
            assert_eq!(clean(" \n ", 0..=9).unwrap(), "");
            let html = "Kiếm Tôn <script>alert(1)</script>";
            assert_eq!(clean(html, 1..=50).unwrap(), html, "text stays text");
        }
    }
}
