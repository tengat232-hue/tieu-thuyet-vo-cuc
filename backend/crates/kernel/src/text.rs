//! Vietnamese-aware text helpers (ADR-013). Exact rules are the `rule`
//! fields of testdata/vectors/text.*.json.

use unicode_normalization::UnicodeNormalization;

/// NFC, đ/Đ to d/D, strip combining marks (NFD), lowercase,
/// trim and collapse whitespace to one space.
#[must_use]
pub fn normalize_vi(s: &str) -> String {
    let nfc: String = s.nfc().collect();
    let replaced: String = nfc
        .chars()
        .map(|c| match c {
            'đ' => 'd',
            'Đ' => 'D',
            other => other,
        })
        .collect();
    let stripped: String = replaced
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect();
    stripped
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `normalize_vi`, runs outside [a-z0-9] become one '-', trim '-',
/// truncate to 80 chars, trim trailing '-'.
#[must_use]
pub fn slugify(s: &str) -> String {
    let normalized = normalize_vi(s);
    let mut slug = String::new();
    let mut last_dash = true; // suppress leading dash
    for c in normalized.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    let mut slug: String = slug.chars().take(80).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// Counts Unicode scalar values after NFC, inclusive bounds.
#[must_use]
pub fn char_len_between(s: &str, min: usize, max: usize) -> bool {
    let n = s.nfc().count();
    n >= min && n <= max
}

/// Why a piece of text was refused (CN-01, #305).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextError {
    /// Shorter or longer than the allowed range of characters.
    Length,
    /// A character that may not appear in this kind of text.
    Character,
    /// More than three combining marks in a row.
    Marks,
    /// Not a pen name, or its comparison key would be empty.
    PenName,
}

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
const PRIVATE_USE: &[(u32, u32)] = &[(0xE000, 0xF8FF), (0xF0000, 0xFFFFD), (0x10_0000, 0x10_FFFD)];

/// General category M (all combining marks), Unicode 15.0.0.
const MARKS: &[(u32, u32)] = &[
    (0x300, 0x36F),
    (0x483, 0x489),
    (0x591, 0x5BD),
    (0x5BF, 0x5BF),
    (0x5C1, 0x5C2),
    (0x5C4, 0x5C5),
    (0x5C7, 0x5C7),
    (0x610, 0x61A),
    (0x64B, 0x65F),
    (0x670, 0x670),
    (0x6D6, 0x6DC),
    (0x6DF, 0x6E4),
    (0x6E7, 0x6E8),
    (0x6EA, 0x6ED),
    (0x711, 0x711),
    (0x730, 0x74A),
    (0x7A6, 0x7B0),
    (0x7EB, 0x7F3),
    (0x7FD, 0x7FD),
    (0x816, 0x819),
    (0x81B, 0x823),
    (0x825, 0x827),
    (0x829, 0x82D),
    (0x859, 0x85B),
    (0x898, 0x89F),
    (0x8CA, 0x8E1),
    (0x8E3, 0x903),
    (0x93A, 0x93C),
    (0x93E, 0x94F),
    (0x951, 0x957),
    (0x962, 0x963),
    (0x981, 0x983),
    (0x9BC, 0x9BC),
    (0x9BE, 0x9C4),
    (0x9C7, 0x9C8),
    (0x9CB, 0x9CD),
    (0x9D7, 0x9D7),
    (0x9E2, 0x9E3),
    (0x9FE, 0x9FE),
    (0xA01, 0xA03),
    (0xA3C, 0xA3C),
    (0xA3E, 0xA42),
    (0xA47, 0xA48),
    (0xA4B, 0xA4D),
    (0xA51, 0xA51),
    (0xA70, 0xA71),
    (0xA75, 0xA75),
    (0xA81, 0xA83),
    (0xABC, 0xABC),
    (0xABE, 0xAC5),
    (0xAC7, 0xAC9),
    (0xACB, 0xACD),
    (0xAE2, 0xAE3),
    (0xAFA, 0xAFF),
    (0xB01, 0xB03),
    (0xB3C, 0xB3C),
    (0xB3E, 0xB44),
    (0xB47, 0xB48),
    (0xB4B, 0xB4D),
    (0xB55, 0xB57),
    (0xB62, 0xB63),
    (0xB82, 0xB82),
    (0xBBE, 0xBC2),
    (0xBC6, 0xBC8),
    (0xBCA, 0xBCD),
    (0xBD7, 0xBD7),
    (0xC00, 0xC04),
    (0xC3C, 0xC3C),
    (0xC3E, 0xC44),
    (0xC46, 0xC48),
    (0xC4A, 0xC4D),
    (0xC55, 0xC56),
    (0xC62, 0xC63),
    (0xC81, 0xC83),
    (0xCBC, 0xCBC),
    (0xCBE, 0xCC4),
    (0xCC6, 0xCC8),
    (0xCCA, 0xCCD),
    (0xCD5, 0xCD6),
    (0xCE2, 0xCE3),
    (0xCF3, 0xCF3),
    (0xD00, 0xD03),
    (0xD3B, 0xD3C),
    (0xD3E, 0xD44),
    (0xD46, 0xD48),
    (0xD4A, 0xD4D),
    (0xD57, 0xD57),
    (0xD62, 0xD63),
    (0xD81, 0xD83),
    (0xDCA, 0xDCA),
    (0xDCF, 0xDD4),
    (0xDD6, 0xDD6),
    (0xDD8, 0xDDF),
    (0xDF2, 0xDF3),
    (0xE31, 0xE31),
    (0xE34, 0xE3A),
    (0xE47, 0xE4E),
    (0xEB1, 0xEB1),
    (0xEB4, 0xEBC),
    (0xEC8, 0xECE),
    (0xF18, 0xF19),
    (0xF35, 0xF35),
    (0xF37, 0xF37),
    (0xF39, 0xF39),
    (0xF3E, 0xF3F),
    (0xF71, 0xF84),
    (0xF86, 0xF87),
    (0xF8D, 0xF97),
    (0xF99, 0xFBC),
    (0xFC6, 0xFC6),
    (0x102B, 0x103E),
    (0x1056, 0x1059),
    (0x105E, 0x1060),
    (0x1062, 0x1064),
    (0x1067, 0x106D),
    (0x1071, 0x1074),
    (0x1082, 0x108D),
    (0x108F, 0x108F),
    (0x109A, 0x109D),
    (0x135D, 0x135F),
    (0x1712, 0x1715),
    (0x1732, 0x1734),
    (0x1752, 0x1753),
    (0x1772, 0x1773),
    (0x17B4, 0x17D3),
    (0x17DD, 0x17DD),
    (0x180B, 0x180D),
    (0x180F, 0x180F),
    (0x1885, 0x1886),
    (0x18A9, 0x18A9),
    (0x1920, 0x192B),
    (0x1930, 0x193B),
    (0x1A17, 0x1A1B),
    (0x1A55, 0x1A5E),
    (0x1A60, 0x1A7C),
    (0x1A7F, 0x1A7F),
    (0x1AB0, 0x1ACE),
    (0x1B00, 0x1B04),
    (0x1B34, 0x1B44),
    (0x1B6B, 0x1B73),
    (0x1B80, 0x1B82),
    (0x1BA1, 0x1BAD),
    (0x1BE6, 0x1BF3),
    (0x1C24, 0x1C37),
    (0x1CD0, 0x1CD2),
    (0x1CD4, 0x1CE8),
    (0x1CED, 0x1CED),
    (0x1CF4, 0x1CF4),
    (0x1CF7, 0x1CF9),
    (0x1DC0, 0x1DFF),
    (0x20D0, 0x20F0),
    (0x2CEF, 0x2CF1),
    (0x2D7F, 0x2D7F),
    (0x2DE0, 0x2DFF),
    (0x302A, 0x302F),
    (0x3099, 0x309A),
    (0xA66F, 0xA672),
    (0xA674, 0xA67D),
    (0xA69E, 0xA69F),
    (0xA6F0, 0xA6F1),
    (0xA802, 0xA802),
    (0xA806, 0xA806),
    (0xA80B, 0xA80B),
    (0xA823, 0xA827),
    (0xA82C, 0xA82C),
    (0xA880, 0xA881),
    (0xA8B4, 0xA8C5),
    (0xA8E0, 0xA8F1),
    (0xA8FF, 0xA8FF),
    (0xA926, 0xA92D),
    (0xA947, 0xA953),
    (0xA980, 0xA983),
    (0xA9B3, 0xA9C0),
    (0xA9E5, 0xA9E5),
    (0xAA29, 0xAA36),
    (0xAA43, 0xAA43),
    (0xAA4C, 0xAA4D),
    (0xAA7B, 0xAA7D),
    (0xAAB0, 0xAAB0),
    (0xAAB2, 0xAAB4),
    (0xAAB7, 0xAAB8),
    (0xAABE, 0xAABF),
    (0xAAC1, 0xAAC1),
    (0xAAEB, 0xAAEF),
    (0xAAF5, 0xAAF6),
    (0xABE3, 0xABEA),
    (0xABEC, 0xABED),
    (0xFB1E, 0xFB1E),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0x101FD, 0x101FD),
    (0x102E0, 0x102E0),
    (0x10376, 0x1037A),
    (0x10A01, 0x10A03),
    (0x10A05, 0x10A06),
    (0x10A0C, 0x10A0F),
    (0x10A38, 0x10A3A),
    (0x10A3F, 0x10A3F),
    (0x10AE5, 0x10AE6),
    (0x10D24, 0x10D27),
    (0x10EAB, 0x10EAC),
    (0x10EFD, 0x10EFF),
    (0x10F46, 0x10F50),
    (0x10F82, 0x10F85),
    (0x11000, 0x11002),
    (0x11038, 0x11046),
    (0x11070, 0x11070),
    (0x11073, 0x11074),
    (0x1107F, 0x11082),
    (0x110B0, 0x110BA),
    (0x110C2, 0x110C2),
    (0x11100, 0x11102),
    (0x11127, 0x11134),
    (0x11145, 0x11146),
    (0x11173, 0x11173),
    (0x11180, 0x11182),
    (0x111B3, 0x111C0),
    (0x111C9, 0x111CC),
    (0x111CE, 0x111CF),
    (0x1122C, 0x11237),
    (0x1123E, 0x1123E),
    (0x11241, 0x11241),
    (0x112DF, 0x112EA),
    (0x11300, 0x11303),
    (0x1133B, 0x1133C),
    (0x1133E, 0x11344),
    (0x11347, 0x11348),
    (0x1134B, 0x1134D),
    (0x11357, 0x11357),
    (0x11362, 0x11363),
    (0x11366, 0x1136C),
    (0x11370, 0x11374),
    (0x11435, 0x11446),
    (0x1145E, 0x1145E),
    (0x114B0, 0x114C3),
    (0x115AF, 0x115B5),
    (0x115B8, 0x115C0),
    (0x115DC, 0x115DD),
    (0x11630, 0x11640),
    (0x116AB, 0x116B7),
    (0x1171D, 0x1172B),
    (0x1182C, 0x1183A),
    (0x11930, 0x11935),
    (0x11937, 0x11938),
    (0x1193B, 0x1193E),
    (0x11940, 0x11940),
    (0x11942, 0x11943),
    (0x119D1, 0x119D7),
    (0x119DA, 0x119E0),
    (0x119E4, 0x119E4),
    (0x11A01, 0x11A0A),
    (0x11A33, 0x11A39),
    (0x11A3B, 0x11A3E),
    (0x11A47, 0x11A47),
    (0x11A51, 0x11A5B),
    (0x11A8A, 0x11A99),
    (0x11C2F, 0x11C36),
    (0x11C38, 0x11C3F),
    (0x11C92, 0x11CA7),
    (0x11CA9, 0x11CB6),
    (0x11D31, 0x11D36),
    (0x11D3A, 0x11D3A),
    (0x11D3C, 0x11D3D),
    (0x11D3F, 0x11D45),
    (0x11D47, 0x11D47),
    (0x11D8A, 0x11D8E),
    (0x11D90, 0x11D91),
    (0x11D93, 0x11D97),
    (0x11EF3, 0x11EF6),
    (0x11F00, 0x11F01),
    (0x11F03, 0x11F03),
    (0x11F34, 0x11F3A),
    (0x11F3E, 0x11F42),
    (0x13440, 0x13440),
    (0x13447, 0x13455),
    (0x16AF0, 0x16AF4),
    (0x16B30, 0x16B36),
    (0x16F4F, 0x16F4F),
    (0x16F51, 0x16F87),
    (0x16F8F, 0x16F92),
    (0x16FE4, 0x16FE4),
    (0x16FF0, 0x16FF1),
    (0x1BC9D, 0x1BC9E),
    (0x1CF00, 0x1CF2D),
    (0x1CF30, 0x1CF46),
    (0x1D165, 0x1D169),
    (0x1D16D, 0x1D172),
    (0x1D17B, 0x1D182),
    (0x1D185, 0x1D18B),
    (0x1D1AA, 0x1D1AD),
    (0x1D242, 0x1D244),
    (0x1DA00, 0x1DA36),
    (0x1DA3B, 0x1DA6C),
    (0x1DA75, 0x1DA75),
    (0x1DA84, 0x1DA84),
    (0x1DA9B, 0x1DA9F),
    (0x1DAA1, 0x1DAAF),
    (0x1E000, 0x1E006),
    (0x1E008, 0x1E018),
    (0x1E01B, 0x1E021),
    (0x1E023, 0x1E024),
    (0x1E026, 0x1E02A),
    (0x1E08F, 0x1E08F),
    (0x1E130, 0x1E136),
    (0x1E2AE, 0x1E2AE),
    (0x1E2EC, 0x1E2EF),
    (0x1E4EC, 0x1E4EF),
    (0x1E8D0, 0x1E8D6),
    (0x1E944, 0x1E94A),
    (0xE0100, 0xE01EF),
];

fn within(c: char, ranges: &[(u32, u32)]) -> bool {
    ranges
        .iter()
        .any(|(from, to)| (*from..=*to).contains(&(c as u32)))
}

fn is_mark(c: char) -> bool {
    MARKS
        .binary_search_by(|(from, to)| {
            if c as u32 > *to {
                std::cmp::Ordering::Less
            } else if (c as u32) < *from {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// A character that changes the direction of the text around it (CN-02).
pub(crate) fn is_direction(c: char) -> bool {
    within(c, DIRECTION)
}

fn refused_everywhere(c: char) -> bool {
    let n = c as u32;
    let noncharacter = (0xFDD0..=0xFDEF).contains(&n) || n & 0xFFFE == 0xFFFE;
    c.is_control() || noncharacter || within(c, DIRECTION) || within(c, PRIVATE_USE)
}

fn clean(s: &str, range: std::ops::RangeInclusive<usize>, line: bool) -> Result<String, TextError> {
    let unified;
    let input = if line {
        s
    } else {
        unified = s.replace("\r\n", "\n").replace('\r', "\n");
        &unified
    };
    let nfc: String = input.nfc().collect();
    let text = nfc.trim();
    let mut marks = 0_usize;
    for c in text.chars() {
        if !line && c == '\n' {
            marks = 0;
            continue;
        }
        if refused_everywhere(c) {
            return Err(TextError::Character);
        }
        if line && (within(c, INVISIBLE) || matches!(c, '\u{2028}' | '\u{2029}')) {
            return Err(TextError::Character);
        }
        if is_mark(c) {
            marks += 1;
            if marks > 3 {
                return Err(TextError::Marks);
            }
        } else {
            marks = 0;
        }
    }
    if !range.contains(&text.chars().count()) {
        return Err(TextError::Length);
    }
    Ok(text.to_owned())
}

/// One line of text: titles, display names, reasons, the banner (CN-01, #305).
/// NFC, trimmed; no line breaks, no invisible or direction characters.
pub fn clean_line(s: &str, range: std::ops::RangeInclusive<usize>) -> Result<String, TextError> {
    clean(s, range, true)
}

/// Longer text: comments, bio, synopsis, chapter blocks (CN-01, #305).
/// Line breaks become `\n`; U+200D stays, because emoji use it.
pub fn clean_text(s: &str, range: std::ops::RangeInclusive<usize>) -> Result<String, TextError> {
    clean(s, range, false)
}

/// A pen name as shown, and the key that look-alikes share (CN-01, #305).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PenName {
    pub shown: String,
    pub key: String,
}

fn pen_letter(c: char) -> bool {
    if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '.' | '\'' | '\u{2019}' | 'đ' | 'Đ') {
        return true;
    }
    // A Vietnamese vowel: a base letter, at most one vowel mark (breve,
    // circumflex, horn) that belongs to it, and at most one tone mark.
    let mut decomposed = c.nfd();
    let Some(base) = decomposed.next() else {
        return false;
    };
    let marks: Vec<char> = decomposed.collect();
    if marks.len() > 2 {
        return false;
    }
    let vowel_marks: &[char] = match base {
        'a' | 'A' => &['\u{306}', '\u{302}'],
        'e' | 'E' | 'o' | 'O' => &['\u{302}', '\u{31B}'],
        'u' | 'U' => &['\u{31B}'],
        'i' | 'I' | 'y' | 'Y' => &[],
        _ => return false,
    };
    // The horn belongs to o and u only, the circumflex not to u.
    let vowel_ok = |m: char| {
        vowel_marks.contains(&m)
            && !(m == '\u{31B}' && matches!(base, 'e' | 'E'))
            && !(m == '\u{302}' && matches!(base, 'u' | 'U'))
    };
    let tones = ['\u{300}', '\u{301}', '\u{303}', '\u{309}', '\u{323}'];
    let vowel_count = marks.iter().filter(|m| vowel_ok(**m)).count();
    let tone_count = marks.iter().filter(|m| tones.contains(m)).count();
    vowel_count + tone_count == marks.len() && vowel_count <= 1 && tone_count <= 1
}

/// A pen name: Vietnamese letters, digits, single spaces and `- . ' ’` only.
/// `key` folds look-alikes together (`0`→`o`, `1` and `i`→`l`).
pub fn clean_pen_name(s: &str) -> Result<PenName, TextError> {
    let nfc: String = s.nfc().collect();
    let shown = nfc.trim();
    if shown.is_empty() || shown.contains("  ") || !shown.chars().all(pen_letter) {
        return Err(TextError::PenName);
    }
    let folded: String = shown.nfkc().collect();
    let key: String = normalize_vi(&folded)
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .map(|c| match c {
            '0' => 'o',
            '1' | 'i' => 'l',
            other => other,
        })
        .collect();
    if key.is_empty() {
        return Err(TextError::PenName);
    }
    Ok(PenName {
        shown: shown.to_owned(),
        key,
    })
}

#[cfg(test)]
mod clean_tests {
    use super::{TextError, clean_line, clean_pen_name, clean_text, is_mark};

    #[test]
    fn marks_table_edges() {
        assert!(is_mark('\u{300}'));
        assert!(is_mark('\u{93E}')); // spacing mark, category Mc
        assert!(!is_mark('a'));
        assert!(!is_mark('\u{2FF}'));
        assert!(is_mark('\u{E01EF}'));
        assert!(!is_mark('\u{E01F0}'));
    }

    #[test]
    fn line_and_text_rules() {
        assert_eq!(clean_line("  Kiếm  ", 1..=9).unwrap(), "Kiếm");
        assert_eq!(clean_text("a\r\nb", 1..=9).unwrap(), "a\nb");
        assert_eq!(clean_line("a\tb", 1..=9), Err(TextError::Character));
        assert_eq!(clean_text("a\tb", 1..=9), Err(TextError::Character));
        assert_eq!(clean_line("ab", 3..=9), Err(TextError::Length));
        assert_eq!(clean_line("a\u{200B}b", 1..=9), Err(TextError::Character));
        assert!(clean_text("a\u{200D}b", 1..=9).is_ok());
        assert_eq!(clean_text("a\u{202E}b", 1..=9), Err(TextError::Character));
        assert_eq!(clean_text("a\u{E000}b", 1..=9), Err(TextError::Character));
        assert_eq!(clean_text("a\u{FDD0}b", 1..=9), Err(TextError::Character));
        assert_eq!(clean_line("a\u{2028}b", 1..=9), Err(TextError::Character));
        let four = format!("x{}y", "\u{301}".repeat(4));
        assert_eq!(clean_text(&four, 1..=50), Err(TextError::Marks));
    }

    #[test]
    fn pen_name_rules() {
        assert_eq!(clean_pen_name("Mộc Lan").unwrap().key, "moclan");
        assert_eq!(clean_pen_name("M0c Lan").unwrap().key, "moclan");
        assert_eq!(clean_pen_name("- . '"), Err(TextError::PenName));
        assert_eq!(clean_pen_name("Mộc  Lan"), Err(TextError::PenName));
        assert_eq!(clean_pen_name("Mộc\u{43E}c"), Err(TextError::PenName));
        assert!(clean_pen_name("Đường 12").is_ok());
        assert!(clean_pen_name("O'Neil").is_ok());
    }
}
