//! Acceptance tests for M0-07 (kernel: BlockDocument and validation).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must
//! not change this file or the golden fixtures. CI installs them from
//! `acceptance/packs/M0-07/` and checks that every test below runs and passes.
//!
//! Required in `backend/crates/kernel/Cargo.toml` [dev-dependencies]:
//! proptest, serde_json.
#![allow(clippy::pedantic)]

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::LazyLock;

use kernel::{AppError, BlockDocument, ParagraphId};
use serde_json::{Value, json};

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

fn read(rel: &str) -> String {
    let p = repo_root().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()))
}

fn vectors(name: &str) -> Value {
    serde_json::from_str(&read(&format!("testdata/vectors/{name}"))).expect("valid JSON")
}

/// CN-02 lets a line break stay in a paragraph; its pack brings the new vector files.
/// The files say which rule holds, so this pack is strict before and after CN-02.
fn verse() -> bool {
    static KEPT: LazyLock<bool> =
        LazyLock::new(|| vectors("blocks.from_plain_text.json")["line_breaks"] == "kept");
    *KEPT
}

fn fixture(name: &str) -> String {
    read(&format!(
        "backend/crates/kernel/tests/fixtures/blocks/{name}"
    ))
}

fn doc(v: Value) -> BlockDocument {
    serde_json::from_value(v).expect("document deserializes")
}

fn para(id: &str, text: &str) -> Value {
    json!({"id": id, "type": "paragraph", "text": text, "marks": []})
}

/// The path of the validation error, after checking the error contract:
/// code `content.invalid`, status 422, exactly one field entry (the path).
fn error_path(d: &BlockDocument) -> Option<String> {
    match d.validate() {
        Ok(()) => None,
        Err(e) => Some(check_error(&e)),
    }
}

fn check_error(e: &AppError) -> String {
    assert_eq!(e.code, "content.invalid", "error code");
    assert_eq!(e.status, 422, "status");
    let fields = e.fields.as_ref().expect("field errors present");
    assert_eq!(fields.len(), 1, "exactly one field path, got {fields:?}");
    fields.keys().next().unwrap().clone()
}

fn path_of(v: Value) -> Option<String> {
    error_path(&doc(v))
}

mod blocks {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn golden_roundtrip() {
        let text = fixture("valid_chapter.json");
        let text = text.trim_end();
        let d: BlockDocument = serde_json::from_str(text).unwrap();
        assert_eq!(error_path(&d), None, "golden chapter is valid");
        assert_eq!(
            serde_json::to_string(&d).unwrap(),
            text,
            "serializes back byte for byte"
        );
    }

    #[test]
    fn serde_names_exact() {
        let v = json!({"version": 1, "blocks": [
            {"id": "a", "type": "paragraph", "text": "x", "marks": [{"mark": "bold", "start": 0, "end": 1}]},
            {"id": "b", "type": "heading", "text": "x", "marks": [{"mark": "italic", "start": 0, "end": 1}]},
            {"id": "c", "type": "quote", "text": "x", "marks": []},
            {"id": "d", "type": "scene_break", "text": "", "marks": []}
        ]});
        let s = serde_json::to_string(&doc(v.clone())).unwrap();
        assert_eq!(
            s,
            r#"{"version":1,"blocks":[{"id":"a","type":"paragraph","text":"x","marks":[{"mark":"bold","start":0,"end":1}]},{"id":"b","type":"heading","text":"x","marks":[{"mark":"italic","start":0,"end":1}]},{"id":"c","type":"quote","text":"x","marks":[]},{"id":"d","type":"scene_break","text":"","marks":[]}]}"#
        );
        // ADR-008: these block types and marks only.
        for bad in [
            json!({"version": 1, "blocks": [{"id": "a", "type": "image", "text": "x", "marks": []}]}),
            json!({"version": 1, "blocks": [{"id": "a", "type": "Paragraph", "text": "x", "marks": []}]}),
            json!({"version": 1, "blocks": [{"id": "a", "type": "paragraph", "text": "x", "marks": [{"mark": "underline", "start": 0, "end": 1}]}]}),
            json!({"version": 1, "blocks": [{"id": "a", "type": "paragraph", "text": "x", "marks": [{"mark": "bold", "start": -1, "end": 1}]}]}),
        ] {
            assert!(
                serde_json::from_value::<BlockDocument>(bad.clone()).is_err(),
                "must not deserialize: {bad}"
            );
        }
    }

    #[test]
    fn rejects_duplicate_ids() {
        let v =
            json!({"version": 1, "blocks": [para("p1", "a"), para("p2", "b"), para("p1", "c")]});
        assert_eq!(path_of(v), Some("blocks[2].id".into()));
    }

    #[test]
    fn rejects_bad_ids() {
        for (id, ok) in [
            ("a", true),
            ("A_b-9", true),
            ("abcdefghijkl", true),
            ("abcdefghijklm", false),
            ("", false),
            ("p 1", false),
            ("p.1", false),
            ("đ", false),
            ("p1\n", false),
        ] {
            let got = path_of(json!({"version": 1, "blocks": [para(id, "a")]}));
            let want = if ok {
                None
            } else {
                Some("blocks[0].id".to_string())
            };
            assert_eq!(got, want, "id {id:?}");
        }
    }

    #[test]
    fn rejects_empty_document() {
        assert_eq!(
            path_of(json!({"version": 1, "blocks": []})),
            Some("blocks".into())
        );
    }

    #[test]
    fn rejects_bad_version() {
        for v in [0, 2, 255] {
            assert_eq!(
                path_of(json!({"version": v, "blocks": [para("p1", "a")]})),
                Some("version".into())
            );
        }
    }

    #[test]
    fn rejects_too_many_blocks() {
        let make = |n: usize| {
            let blocks: Vec<Value> = (0..n).map(|i| para(&format!("p{i}"), "a")).collect();
            json!({"version": 1, "blocks": blocks})
        };
        assert_eq!(path_of(make(5_000)), None, "5,000 blocks are allowed");
        assert_eq!(path_of(make(5_001)), Some("blocks".into()));
    }

    #[test]
    fn scene_break_must_be_empty() {
        let sb = |text: &str, marks: Value| json!({"id": "s", "type": "scene_break", "text": text, "marks": marks});
        assert_eq!(
            path_of(json!({"version": 1, "blocks": [para("p", "a"), sb("", json!([]))]})),
            None
        );
        assert_eq!(
            path_of(json!({"version": 1, "blocks": [para("p", "a"), sb("x", json!([]))]})),
            Some("blocks[1].text".into())
        );
        assert_eq!(
            path_of(
                json!({"version": 1, "blocks": [sb("", json!([{"mark": "bold", "start": 0, "end": 1}]))]})
            ),
            Some("blocks[0].marks".into())
        );
        assert_eq!(
            path_of(
                json!({"version": 1, "blocks": [sb("x", json!([{"mark": "bold", "start": 0, "end": 1}]))]})
            ),
            Some("blocks[0].text".into()),
            "text comes before marks"
        );
    }

    #[test]
    fn rejects_control_chars() {
        let block = |kind: &str, text: &str| json!({"version": 1, "blocks": [{"id": "p", "type": kind, "text": text, "marks": []}]});
        assert_eq!(
            path_of(block("quote", "dòng một\ndòng hai")),
            None,
            "\\n is allowed in quotes"
        );
        for (kind, allowed) in [("paragraph", verse()), ("heading", false)] {
            assert_eq!(
                path_of(block(kind, "a\nb")),
                (!allowed).then(|| "blocks[0].text".into()),
                "\\n in {kind}"
            );
        }
        for c in [
            '\u{0}', '\u{1}', '\t', '\r', '\u{1b}', '\u{7f}', '\u{85}', '\u{9f}',
        ] {
            for kind in ["paragraph", "heading", "quote"] {
                let text = format!("a{c}b");
                assert_eq!(
                    path_of(block(kind, &text)),
                    Some("blocks[0].text".into()),
                    "{c:?} in {kind}"
                );
            }
        }
        // Not control characters (Unicode Cc): accepted unchanged.
        assert_eq!(path_of(block("paragraph", "a\u{200b}b\u{a0}c")), None);
    }

    #[test]
    fn text_length_limits() {
        let one = |text: String| json!({"version": 1, "blocks": [para("p", &text)]});
        assert_eq!(
            path_of(one("ệ".repeat(20_000))),
            None,
            "20,000 characters (not bytes)"
        );
        assert_eq!(path_of(one("😀".repeat(20_000))), None);
        assert_eq!(
            path_of(one("a".repeat(20_001))),
            Some("blocks[0].text".into())
        );
        assert_eq!(path_of(one(String::new())), Some("blocks[0].text".into()));
        let h = json!({"version": 1, "blocks": [{"id": "h", "type": "heading", "text": "", "marks": []}]});
        assert_eq!(path_of(h), Some("blocks[0].text".into()));
    }

    #[test]
    fn rejects_mark_out_of_bounds() {
        let with = |text: &str, start: u32, end: u32| {
            json!({"version": 1, "blocks": [{"id": "p", "type": "paragraph", "text": text,
                "marks": [{"mark": "italic", "start": 0, "end": 1}, {"mark": "bold", "start": start, "end": end}]}]})
        };
        assert_eq!(path_of(with("abc", 0, 3)), None);
        assert_eq!(
            path_of(with("😀ab", 1, 3)),
            None,
            "offsets are scalar values"
        );
        assert_eq!(path_of(with("ệệ", 0, 2)), None);
        for (text, s, e) in [
            ("abc", 1, 1),
            ("abc", 2, 1),
            ("abc", 0, 4),
            ("😀ab", 0, 4),
            ("ệệ", 1, 3),
            ("abc", 3, 3),
            ("abc", u32::MAX - 1, u32::MAX),
        ] {
            assert_eq!(
                path_of(with(text, s, e)),
                Some("blocks[0].marks[1]".into()),
                "{text:?} [{s},{e})"
            );
        }
    }

    #[test]
    fn rejects_overlapping_same_mark() {
        let marks = |m: Value| json!({"version": 1, "blocks": [{"id": "p", "type": "paragraph", "text": "abcdefgh", "marks": m}]});
        let ok = [
            json!([{"mark": "bold", "start": 0, "end": 3}, {"mark": "bold", "start": 3, "end": 6}]),
            json!([{"mark": "bold", "start": 0, "end": 4}, {"mark": "italic", "start": 2, "end": 6}]),
            json!([{"mark": "bold", "start": 5, "end": 8}, {"mark": "bold", "start": 0, "end": 5}]),
        ];
        for m in ok {
            assert_eq!(path_of(marks(m.clone())), None, "{m}");
        }
        let bad = [
            (
                json!([{"mark": "bold", "start": 0, "end": 3}, {"mark": "bold", "start": 2, "end": 5}]),
                1,
            ),
            (
                json!([{"mark": "bold", "start": 3, "end": 6}, {"mark": "bold", "start": 0, "end": 4}]),
                1,
            ),
            (
                json!([{"mark": "bold", "start": 0, "end": 2}, {"mark": "italic", "start": 0, "end": 8}, {"mark": "bold", "start": 4, "end": 6}, {"mark": "bold", "start": 1, "end": 5}]),
                3,
            ),
            (
                json!([{"mark": "italic", "start": 0, "end": 8}, {"mark": "italic", "start": 2, "end": 3}]),
                1,
            ),
            (
                json!([{"mark": "bold", "start": 0, "end": 8}, {"mark": "bold", "start": 0, "end": 8}]),
                1,
            ),
        ];
        for (m, j) in bad {
            assert_eq!(
                path_of(marks(m.clone())),
                Some(format!("blocks[0].marks[{j}]")),
                "{m}"
            );
        }
    }

    #[test]
    fn first_failing_field_in_document_order() {
        // version before blocks
        assert_eq!(
            path_of(json!({"version": 2, "blocks": []})),
            Some("version".into())
        );
        // within a block: id, then text, then marks
        let b = json!({"version": 1, "blocks": [{"id": "bad id", "type": "paragraph", "text": "", "marks": [{"mark": "bold", "start": 0, "end": 9}]}]});
        assert_eq!(path_of(b), Some("blocks[0].id".into()));
        let b = json!({"version": 1, "blocks": [{"id": "p", "type": "paragraph", "text": "", "marks": [{"mark": "bold", "start": 0, "end": 9}]}]});
        assert_eq!(path_of(b), Some("blocks[0].text".into()));
        // earlier block wins over a later one
        let b = json!({"version": 1, "blocks": [
            {"id": "p1", "type": "paragraph", "text": "ab", "marks": [{"mark": "bold", "start": 0, "end": 3}]},
            {"id": "bad id", "type": "paragraph", "text": "", "marks": []}
        ]});
        assert_eq!(path_of(b), Some("blocks[0].marks[0]".into()));
    }

    /// 1 MB = 1,048,576 bytes of the compact JSON serialization.
    #[test]
    fn rejects_over_1mb() {
        const LIMIT: usize = 1_048_576;
        let build = |target: usize| -> BlockDocument {
            let mut blocks = Vec::new();
            let mut i = 0;
            loop {
                blocks.push(para(&format!("p{i}"), &"a".repeat(20_000)));
                i += 1;
                let size = serde_json::to_vec(&json!({"version": 1, "blocks": blocks}))
                    .unwrap()
                    .len();
                if size >= target {
                    let excess = size - target;
                    let n = blocks.len();
                    if excess < 20_000 {
                        blocks[n - 1]["text"] = Value::String("a".repeat(20_000 - excess));
                    } else {
                        blocks[n - 1]["text"] = Value::String("a".into());
                        blocks[n - 2]["text"] =
                            Value::String("a".repeat(20_000 - (excess - 19_999)));
                    }
                    break;
                }
            }
            let d = doc(json!({"version": 1, "blocks": blocks}));
            assert_eq!(serde_json::to_vec(&d).unwrap().len(), target, "test setup");
            d
        };
        assert_eq!(error_path(&build(LIMIT)), None, "exactly 1 MiB is allowed");
        assert_eq!(error_path(&build(LIMIT + 1)), Some("blocks".into()));
        assert_eq!(error_path(&build(3 * LIMIT)), Some("blocks".into()));
    }

    #[test]
    fn html_is_plain_text() {
        let text = "<script>alert(1)</script> &amp; <b>đậm</b>";
        let d = doc(json!({"version": 1, "blocks": [para("p1", text)]}));
        assert_eq!(error_path(&d), None);
        assert_eq!(d.blocks[0].text, text, "unchanged");
        let s = serde_json::to_string(&d).unwrap();
        assert!(
            s.contains("<script>alert(1)</script> &amp; <b>đậm</b>"),
            "{s}"
        );
    }

    #[test]
    fn word_count_golden() {
        let d: BlockDocument =
            serde_json::from_str(fixture("valid_chapter.json").trim_end()).unwrap();
        let meta: Value = serde_json::from_str(&fixture("valid_chapter.meta.json")).unwrap();
        assert_eq!(
            u64::from(d.word_count()),
            meta["word_count"].as_u64().unwrap()
        );
    }

    #[test]
    fn paragraph_ids_in_order() {
        let d: BlockDocument =
            serde_json::from_str(fixture("valid_chapter.json").trim_end()).unwrap();
        let meta: Value = serde_json::from_str(&fixture("valid_chapter.meta.json")).unwrap();
        let got: Vec<String> = d.paragraph_ids().map(|p| p.as_str().to_owned()).collect();
        let want: Vec<String> = meta["paragraph_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(got, want, "every block's id, in document order");
    }

    #[test]
    fn from_plain_text_splits_paragraphs() {
        let mut calls = 0;
        let d = BlockDocument::from_plain_text(
            "Đoạn một\ndòng tiếp.\n\n\n  Đoạn hai.  \r\n\r\nĐoạn ba.",
            || {
                calls += 1;
                ParagraphId::new(format!("x{calls}"))
            },
        );
        assert_eq!(calls, 3, "id_gen is called once per paragraph");
        assert_eq!(d.version, 1);
        let texts: Vec<&str> = d.blocks.iter().map(|b| b.text.as_str()).collect();
        let first = if verse() {
            "Đoạn một\ndòng tiếp."
        } else {
            "Đoạn một dòng tiếp."
        };
        assert_eq!(texts, [first, "Đoạn hai.", "Đoạn ba."]);
        let ids: Vec<&str> = d.blocks.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["x1", "x2", "x3"]);
        assert!(d.blocks.iter().all(|b| b.marks.is_empty()));
        assert_eq!(error_path(&d), None, "the result is a valid document");
        let empty =
            BlockDocument::from_plain_text("  \n\n \r\n", || panic!("no paragraphs, no ids"));
        assert!(empty.blocks.is_empty());
    }

    #[test]
    fn vectors_validate() {
        let v = vectors("blocks.validate.json");
        let cases = v["cases"].as_array().unwrap();
        assert!(cases.len() >= 20);
        for c in cases {
            let want = c["expected_error_path"].as_str().map(str::to_owned);
            assert_eq!(path_of(c["document"].clone()), want, "case {}", c["name"]);
        }
    }

    #[test]
    fn vectors_word_count() {
        let v = vectors("blocks.word_count.json");
        for c in v["cases"].as_array().unwrap() {
            let d = doc(c["document"].clone());
            assert_eq!(
                u64::from(d.word_count()),
                c["expected"].as_u64().unwrap(),
                "case {}",
                c["name"]
            );
        }
    }

    #[test]
    fn vectors_from_plain_text() {
        let v = vectors("blocks.from_plain_text.json");
        for c in v["cases"].as_array().unwrap() {
            let mut n = 0;
            let d = BlockDocument::from_plain_text(c["input"].as_str().unwrap(), || {
                n += 1;
                ParagraphId::new(format!("p{n}"))
            });
            let got = serde_json::to_value(&d.blocks).unwrap();
            assert_eq!(got, c["expected_blocks"], "case {}", c["name"]);
        }
    }

    // ---------- independent reference model for property tests ----------

    #[derive(Clone, Debug)]
    struct RBlock {
        id: String,
        kind: &'static str,
        text: String,
        marks: Vec<(&'static str, u32, u32)>,
    }

    fn to_json(version: u8, blocks: &[RBlock]) -> Value {
        let bl: Vec<Value> = blocks
            .iter()
            .map(|b| {
                let m: Vec<Value> = b
                    .marks
                    .iter()
                    .map(|(k, s, e)| json!({"mark": k, "start": s, "end": e}))
                    .collect();
                json!({"id": b.id, "type": b.kind, "text": b.text, "marks": m})
            })
            .collect();
        json!({"version": version, "blocks": bl})
    }

    fn reference_path(version: u8, blocks: &[RBlock]) -> Option<String> {
        if version != 1 {
            return Some("version".into());
        }
        if blocks.is_empty() || blocks.len() > 5_000 {
            return Some("blocks".into());
        }
        let mut seen = HashSet::new();
        for (i, b) in blocks.iter().enumerate() {
            let id_ok = (1..=12).contains(&b.id.chars().count())
                && b.id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !id_ok || !seen.insert(b.id.clone()) {
                return Some(format!("blocks[{i}].id"));
            }
            let n = b.text.chars().count();
            if b.kind == "scene_break" {
                if n != 0 {
                    return Some(format!("blocks[{i}].text"));
                }
                if !b.marks.is_empty() {
                    return Some(format!("blocks[{i}].marks"));
                }
                continue;
            }
            let lines = b.kind == "quote" || (b.kind == "paragraph" && verse());
            let bad_char = b
                .text
                .chars()
                .any(|c| c.is_control() && (c != '\n' || !lines));
            if n == 0 || n > 20_000 || bad_char {
                return Some(format!("blocks[{i}].text"));
            }
            for (j, &(k, s, e)) in b.marks.iter().enumerate() {
                if s >= e || (e as usize) > n {
                    return Some(format!("blocks[{i}].marks[{j}]"));
                }
                let overlaps = b.marks[..j].iter().any(|&(k2, s2, e2)| {
                    k2 == k && s2 < e2 && (e2 as usize) <= n && s < e2 && s2 < e
                });
                if overlaps {
                    return Some(format!("blocks[{i}].marks[{j}]"));
                }
            }
        }
        None
    }

    fn rblock() -> impl Strategy<Value = RBlock> {
        let id = prop_oneof![
            8 => "[a-c][0-3]",
            1 => "[A-Za-z0-9_-]{1,13}",
            1 => "[a-z .đ]{0,3}",
        ];
        let kind = prop_oneof![
            4 => Just("paragraph"),
            1 => Just("heading"),
            2 => Just("quote"),
            1 => Just("scene_break"),
        ];
        let text = prop_oneof![
            6 => "[a-zệ😀 ]{1,12}",
            1 => "[a-z\\n\\t\\x01]{0,6}",
            1 => Just(String::new()),
        ];
        let mark = (
            prop_oneof![Just("bold"), Just("italic")],
            0u32..14,
            0u32..14,
        );
        (id, kind, text, proptest::collection::vec(mark, 0..4)).prop_map(
            |(id, kind, text, marks)| RBlock {
                id,
                kind,
                text,
                marks,
            },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]

        /// validate() reports exactly what the written rules say, path included.
        #[test]
        fn prop_validate_matches_reference(
            version in prop_oneof![9 => Just(1u8), 1 => any::<u8>()],
            blocks in proptest::collection::vec(rblock(), 0..6),
        ) {
            let d = doc(to_json(version, &blocks));
            prop_assert_eq!(error_path(&d), reference_path(version, &blocks));
        }

        /// Valid documents survive a JSON round trip unchanged.
        #[test]
        fn prop_valid_roundtrip(blocks in proptest::collection::vec(rblock(), 1..6)) {
            let v = to_json(1, &blocks);
            if reference_path(1, &blocks).is_none() {
                let d = doc(v.clone());
                prop_assert_eq!(serde_json::to_value(&d).unwrap(), v);
            }
        }

        /// from_plain_text follows the vector file's rule on generated text.
        #[test]
        fn prop_from_plain_text_matches_rule(input in "[ab ệ\n\r]{0,40}") {
            let mut n = 0;
            let d = BlockDocument::from_plain_text(&input, || { n += 1; ParagraphId::new(format!("p{n}")) });
            let norm = input.replace("\r\n", "\n").replace('\r', "\n");
            let between = if verse() { "\n" } else { " " };
            let mut want: Vec<String> = Vec::new();
            let mut cur: Vec<String> = Vec::new();
            for line in norm.split('\n') {
                if line.trim().is_empty() {
                    if !cur.is_empty() { want.push(cur.join(between)); cur.clear(); }
                } else {
                    cur.push(line.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
                }
            }
            if !cur.is_empty() { want.push(cur.join(between)); }
            let got: Vec<String> = d.blocks.iter().map(|b| b.text.clone()).collect();
            prop_assert_eq!(got, want);
            prop_assert_eq!(n, d.blocks.len());
            prop_assert!(d.blocks.iter().all(|b| serde_json::to_value(b).unwrap()["type"] == "paragraph"));
        }

        #[test]
        fn prop_word_count_matches_rule(blocks in proptest::collection::vec(rblock(), 1..6)) {
            let d = doc(to_json(1, &blocks));
            let want: usize = blocks.iter().filter(|b| b.kind != "scene_break").map(|b| b.text.split_whitespace().count()).sum();
            prop_assert_eq!(d.word_count() as usize, want);
        }
    }

    // ---------- resource budgets (ADR-048) ----------

    fn best_of_5(d: &BlockDocument) -> u128 {
        (0..5)
            .map(|_| {
                let t = std::time::Instant::now();
                let _ = std::hint::black_box(std::hint::black_box(d).validate());
                t.elapsed().as_nanos()
            })
            .min()
            .unwrap()
            .max(1)
    }

    /// Overlap and bounds checks must be near-linear in the number of marks:
    /// 8x the marks may cost at most 24x the time (a pairwise check is ~64x).
    #[test]
    fn budget_validate_linear_in_marks() {
        let make = |n: u32| {
            let marks: Vec<Value> = (0..n)
                .flat_map(|i| {
                    [
                        json!({"mark": "bold", "start": 2 * i, "end": 2 * i + 1}),
                        json!({"mark": "italic", "start": 2 * i, "end": 2 * i + 2}),
                    ]
                })
                .collect();
            doc(
                json!({"version": 1, "blocks": [{"id": "p", "type": "paragraph", "text": "a".repeat(20_000), "marks": marks}]}),
            )
        };
        let (small, large) = (make(1_250), make(10_000));
        assert_eq!(error_path(&large), None);
        let (ts, tl) = (best_of_5(&small), best_of_5(&large));
        assert!(tl <= ts * 24, "marks: {ts} ns for 1x, {tl} ns for 8x");
    }

    /// Duplicate-id detection must be near-linear in the number of blocks.
    #[test]
    fn budget_validate_linear_in_blocks() {
        let make = |n: usize| {
            let blocks: Vec<Value> = (0..n)
                .map(|i| json!({"id": format!("p{i}"), "type": "paragraph", "text": "Một đoạn văn ngắn.", "marks": [{"mark": "bold", "start": 0, "end": 3}]}))
                .collect();
            doc(json!({"version": 1, "blocks": blocks}))
        };
        let (small, large) = (make(625), make(5_000));
        assert_eq!(error_path(&large), None);
        let (ts, tl) = (best_of_5(&small), best_of_5(&large));
        assert!(tl <= ts * 24, "blocks: {ts} ns for 1x, {tl} ns for 8x");
    }
}
