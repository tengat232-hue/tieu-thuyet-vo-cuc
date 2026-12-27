//! Acceptance tests for CN-02 (chapter blocks: verse and clean import, #285).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-02/` and checks
//! that every test below runs and passes.
#![allow(clippy::pedantic)]

use std::path::PathBuf;

use kernel::{AppError, BlockDocument, ParagraphId};
use proptest::prelude::*;
use serde_json::{Value, json};

fn vectors(name: &str) -> Value {
    let root = std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    );
    let path = root.join("testdata/vectors").join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("valid JSON")
}

fn import(text: &str) -> BlockDocument {
    let mut n = 0;
    BlockDocument::from_plain_text(text, || {
        n += 1;
        ParagraphId::new(format!("p{n}"))
    })
}

fn document(value: &Value) -> BlockDocument {
    serde_json::from_value(value.clone()).expect("document deserializes")
}

/// `None`: the document is good. Otherwise the one field that the error names.
fn refused_at(document: &BlockDocument) -> Option<String> {
    let error: AppError = document.validate().err()?;
    assert_eq!((error.code, error.status), ("content.invalid", 422));
    let fields = error.fields.expect("the error names a field");
    assert_eq!(fields.len(), 1, "one field only: {fields:?}");
    fields.into_keys().next()
}

fn one_block(kind: &str, text: &str) -> BlockDocument {
    document(&json!({"version": 1, "blocks": [
        {"id": "p1", "type": kind, "text": text, "marks": []}
    ]}))
}

/// Characters that change the direction of the text around them.
#[rustfmt::skip]
const DIRECTION: [char; 12] = [
    '\u{61c}', '\u{200e}', '\u{200f}',
    '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

fn turns_text(c: char) -> bool {
    DIRECTION.contains(&c)
}

/// White space that an import turns into one space.
fn is_space(c: char) -> bool {
    c == '\t' || (c.is_whitespace() && !c.is_control())
}

/// The rule of the spec, written a second time and in another way: character by character.
fn reference_import(input: &str) -> Vec<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut paragraph = String::new();
    let mut line = String::new();
    let mut gap = false;
    let mut characters = input.strip_prefix('\u{feff}').unwrap_or(input).chars();
    let mut held = characters.next();
    loop {
        let c = held;
        held = characters.next();
        match c {
            Some('\r') if held == Some('\n') => {}
            Some('\r' | '\n') | None => {
                if line.is_empty() {
                    if !paragraph.is_empty() {
                        paragraphs.push(std::mem::take(&mut paragraph));
                    }
                } else {
                    if !paragraph.is_empty() {
                        paragraph.push('\n');
                    }
                    paragraph.push_str(&std::mem::take(&mut line));
                }
                gap = false;
                if c.is_none() {
                    if !paragraph.is_empty() {
                        paragraphs.push(paragraph);
                    }
                    return paragraphs;
                }
            }
            Some(c) if is_space(c) => gap = true,
            Some(c) => {
                if gap && !line.is_empty() {
                    line.push(' ');
                }
                gap = false;
                line.push(c);
            }
        }
    }
}

#[rustfmt::skip]
const ALPHABET: &[char] = &[
    'a', 'b', 'ệ', '😀', ' ', ' ', '\n', '\n', '\n', '\r', '\t', '\u{0}', '\u{b}', '\u{c}',
    '\u{85}', '\u{a0}', '\u{2028}', '\u{3000}', '\u{200d}', '\u{feff}', '\u{202e}', '\u{2066}',
];

mod blocks {
    use super::*;

    #[test]
    fn vectors_from_plain_text() {
        let file = vectors("blocks.from_plain_text.json");
        assert_eq!(file["line_breaks"], "kept", "the vectors of CN-02");
        let cases = file["cases"].as_array().unwrap();
        assert!(cases.len() >= 25, "only {} cases", cases.len());
        for case in cases {
            let name = &case["name"];
            let imported = import(case["input"].as_str().unwrap());
            assert_eq!(imported.version, 1, "{name}");
            assert_eq!(
                serde_json::to_value(&imported.blocks).unwrap(),
                case["expected_blocks"],
                "{name}"
            );
            assert_eq!(
                refused_at(&imported).as_deref(),
                case["expected_error_path"].as_str(),
                "{name}: what validate says"
            );
            // Parsed again, as after the database, it is still the same.
            let stored = serde_json::to_string(&imported).unwrap();
            let read: BlockDocument = serde_json::from_str(&stored).unwrap();
            assert_eq!(read, imported, "{name}");
        }

        // What somebody sends is held to the same rule, and nothing is repaired for them.
        let file = vectors("blocks.validate.json");
        let cases = file["cases"].as_array().unwrap();
        assert!(cases.len() >= 40, "only {} cases", cases.len());
        for case in cases {
            let sent = document(&case["document"]);
            assert_eq!(
                refused_at(&sent).as_deref(),
                case["expected_error_path"].as_str(),
                "{}",
                case["name"]
            );
        }

        // Each character on its own, in each kind of block.
        let characters = (0..0x3000_u32)
            .chain(0xFE00..=0xFFFF)
            .filter_map(char::from_u32);
        for c in characters {
            for kind in ["paragraph", "quote", "heading"] {
                let line_break = c == '\n' && kind != "heading";
                let bad = (c.is_control() && !line_break) || turns_text(c);
                assert_eq!(
                    refused_at(&one_block(kind, &format!("a{c}b"))).as_deref(),
                    bad.then_some("blocks[0].text"),
                    "U+{:04X} in a {kind}",
                    c as u32
                );
            }
        }

        // A line break counts as one character of the 20,000.
        let verse = format!("{}\n{}", "ă".repeat(9_999), "b".repeat(10_000));
        assert_eq!(refused_at(&import(&verse)), None);
        assert_eq!(
            refused_at(&import(&format!("{verse}c"))).as_deref(),
            Some("blocks[0].text")
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]

        /// The new version of the M0-07 test with this name: lines stay, and nothing
        /// that `validate` must see is lost on the way.
        #[test]
        fn prop_from_plain_text_matches_rule(
            input in proptest::collection::vec(proptest::sample::select(ALPHABET), 0..60)
        ) {
            let input: String = input.into_iter().collect();
            let imported = import(&input);
            let got: Vec<&str> = imported.blocks.iter().map(|b| b.text.as_str()).collect();
            let want = reference_import(&input);
            prop_assert_eq!(&got, &want);
            let ids: Vec<&str> = imported.paragraph_ids().map(ParagraphId::as_str).collect();
            let counted: Vec<String> = (1..=want.len()).map(|n| format!("p{n}")).collect();
            prop_assert_eq!(ids, counted);
            let first_bad = want.iter().position(|text| {
                text.chars().any(|c| (c.is_control() && c != '\n') || turns_text(c))
            });
            let path = match first_bad {
                _ if want.is_empty() => Some("blocks".to_owned()),
                Some(i) => Some(format!("blocks[{i}].text")),
                None => None,
            };
            prop_assert_eq!(refused_at(&imported), path);
        }
    }
}
