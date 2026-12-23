//! `vocuc cache-tags --json` and `vocuc error-codes --json` (M0-32): the lists the
//! frontend contract check compares with. Neither needs configuration or a database.

use std::process::{Command, Output};

fn vocuc(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(args)
        .env_clear()
        .output()
        .expect("run vocuc")
}

fn json_list(args: &[&str]) -> Vec<String> {
    let out = vocuc(args);
    assert_eq!(out.status.code(), Some(0), "{args:?}");
    serde_json::from_slice(&out.stdout).expect("a JSON array of strings")
}

#[test]
fn cache_tags_prints_the_kernel_patterns() {
    assert_eq!(
        json_list(&["cache-tags", "--json"]),
        kernel::CacheTag::all_patterns()
    );
}

#[test]
fn error_codes_are_the_module_codes_sorted() {
    let codes = json_list(&["error-codes", "--json"]);
    assert!(codes.contains(&"catalog.story_not_found".to_owned()));
    assert!(codes.contains(&"catalog.bad_slug".to_owned()));
    assert!(codes.is_sorted(), "{codes:?}");
}

#[test]
fn both_need_the_json_flag() {
    for args in [
        &["cache-tags"][..],
        &["error-codes"],
        &["cache-tags", "--yaml"],
        &["error-codes", "--json", "extra"],
    ] {
        let out = vocuc(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("--json"));
    }
}
