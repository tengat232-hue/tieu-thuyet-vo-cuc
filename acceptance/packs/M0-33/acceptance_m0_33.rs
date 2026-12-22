//! Acceptance tests for M0-33 (`archtest`: architecture & boundary invariants).
//!
//! Written by a test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-33/` and checks
//! that every test below runs and passes.
#![allow(clippy::pedantic)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use regex::Regex;
use serde_json::{Value, json};
use syn::{Item, UseTree, Visibility};

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("archtest-{tag}-{}-{n}", std::process::id()))
}

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

fn allowed_table() -> BTreeMap<&'static str, BTreeSet<&'static str>> {
    let rows: &[(&str, &[&str])] = &[
        ("governance", &[]),
        ("identity", &["governance"]),
        ("media", &["identity", "governance"]),
        ("catalog", &["identity", "media", "governance"]),
        ("library", &["catalog", "identity"]),
        ("community", &["catalog", "identity", "governance"]),
        ("stats", &["catalog", "library", "community"]),
        ("discovery", &["catalog", "stats", "identity"]),
        (
            "notify",
            &["identity", "catalog", "community", "moderation"],
        ),
        (
            "moderation",
            &["catalog", "community", "identity", "governance"],
        ),
        (
            "console",
            &["stats", "moderation", "catalog", "governance", "identity"],
        ),
    ];
    rows.iter()
        .map(|(m, deps)| (*m, deps.iter().copied().collect()))
        .collect()
}

fn load_cargo_metadata(root: &Path) -> Value {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root.join("backend"))
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid cargo metadata JSON")
}

fn check_allowed_dependencies(metadata: &Value) -> Vec<String> {
    let table = allowed_table();
    let packages = metadata["packages"].as_array().expect("packages array");
    let mut violations = Vec::new();
    for pkg in packages {
        let name = pkg["name"].as_str().unwrap_or("");
        let manifest = pkg["manifest_path"].as_str().unwrap_or("");
        let is_module = manifest.contains("/crates/modules/") || table.contains_key(name);
        let deps = pkg["dependencies"].as_array().cloned().unwrap_or_default();
        for dep in &deps {
            let dep_name = dep["name"].as_str().unwrap_or("");
            if name != "server" && dep_name == "server" {
                violations.push(format!("{name}: must not depend on server"));
            }
            if dep_name == "archtest" && name != "archtest" {
                violations.push(format!("{name}: must not depend on dev-only archtest"));
            }
            if is_module {
                let is_normal = dep["kind"].is_null();
                if !is_normal {
                    continue;
                }
                let Some(allowed) = table.get(name) else {
                    violations.push(format!("unknown module crate: {name}"));
                    continue;
                };
                if table.contains_key(dep_name) && !allowed.contains(dep_name) {
                    violations.push(format!(
                        "{name}: forbidden dependency on module {dep_name}"
                    ));
                }
            }
        }
    }
    violations
}

fn is_pub_api_module_use(u: &syn::ItemUse) -> bool {
    if let UseTree::Path(path) = &u.tree
        && path.ident == "api"
        && let UseTree::Name(name) = path.tree.as_ref()
    {
        return name.ident == "module";
    }
    false
}

fn check_public_surface_file(path: &Path) -> Vec<String> {
    let src = fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let file = syn::parse_file(&src)
        .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    let mut violations = Vec::new();
    let mut has_api = false;
    let mut has_module = false;

    for item in &file.items {
        match item {
            Item::Mod(m) if matches!(m.vis, Visibility::Public(_)) => {
                if m.ident == "api" {
                    has_api = true;
                } else {
                    violations.push(format!(
                        "{}: forbidden pub mod {}",
                        path.display(),
                        m.ident
                    ));
                }
            }
            Item::Fn(f) if matches!(f.vis, Visibility::Public(_)) => {
                if f.sig.ident == "module" {
                    has_module = true;
                } else {
                    violations.push(format!(
                        "{}: forbidden pub fn {}",
                        path.display(),
                        f.sig.ident
                    ));
                }
            }
            Item::Use(u) if matches!(u.vis, Visibility::Public(_)) => {
                if is_pub_api_module_use(u) {
                    has_module = true;
                } else {
                    violations.push(format!("{}: forbidden pub use", path.display()));
                }
            }
            Item::Struct(s) if matches!(s.vis, Visibility::Public(_)) => {
                violations.push(format!(
                    "{}: forbidden pub struct {}",
                    path.display(),
                    s.ident
                ));
            }
            Item::Enum(e) if matches!(e.vis, Visibility::Public(_)) => {
                violations.push(format!(
                    "{}: forbidden pub enum {}",
                    path.display(),
                    e.ident
                ));
            }
            Item::Trait(t) if matches!(t.vis, Visibility::Public(_)) => {
                violations.push(format!(
                    "{}: forbidden pub trait {}",
                    path.display(),
                    t.ident
                ));
            }
            Item::Const(c) if matches!(c.vis, Visibility::Public(_)) => {
                violations.push(format!(
                    "{}: forbidden pub const {}",
                    path.display(),
                    c.ident
                ));
            }
            Item::Static(s) if matches!(s.vis, Visibility::Public(_)) => {
                violations.push(format!(
                    "{}: forbidden pub static {}",
                    path.display(),
                    s.ident
                ));
            }
            Item::Type(t) if matches!(t.vis, Visibility::Public(_)) => {
                violations.push(format!(
                    "{}: forbidden pub type {}",
                    path.display(),
                    t.ident
                ));
            }
            _ => {}
        }
    }
    if !has_api {
        violations.push(format!("{}: missing pub mod api;", path.display()));
    }
    if !has_module {
        violations.push(format!(
            "{}: missing pub fn module() or pub use api::module;",
            path.display()
        ));
    }
    violations
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn strip_line_comment(line: &str, marker: &str) -> &str {
    line.split(marker).next().unwrap_or(line)
}

fn check_sql_schema_dir(modules_dir: &Path) -> Vec<String> {
    let re = Regex::new(
        r"\b(identity|catalog|library|community|stats|discovery|moderation|governance|notify|media|platform)\.[a-z_]+",
    )
    .expect("schema regex");
    let mut violations = Vec::new();
    let Ok(entries) = fs::read_dir(modules_dir) else {
        return vec![format!("missing modules dir: {}", modules_dir.display())];
    };
    for entry in entries.flatten() {
        let mod_dir = entry.path();
        if !mod_dir.is_dir() {
            continue;
        }
        let owner = entry.file_name().to_string_lossy().into_owned();
        let mut files = Vec::new();
        collect_files(&mod_dir.join("src"), &mut files);
        for file in files {
            let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext != "rs" && ext != "sql" {
                continue;
            }
            let content = fs::read_to_string(&file).unwrap_or_default();
            let marker = if ext == "sql" { "--" } else { "//" };
            for (idx, line) in content.lines().enumerate() {
                let code = strip_line_comment(line, marker);
                for cap in re.captures_iter(code) {
                    let full = cap.get(0).unwrap().as_str();
                    let schema = cap.get(1).unwrap().as_str();
                    if schema != owner {
                        violations.push(format!(
                            "{}:{}: module {owner} references {full}",
                            file.display(),
                            idx + 1
                        ));
                    }
                    if full == "platform.jobs" && owner != "platform" {
                        violations.push(format!(
                            "{}:{}: platform.jobs accessed outside platform",
                            file.display(),
                            idx + 1
                        ));
                    }
                }
            }
        }
    }
    violations
}

fn check_migrations_dir(dir: &Path) -> Vec<String> {
    let name_re = Regex::new(
        r"^(\d{4})_(platform|identity|catalog|library|community|stats|discovery|moderation|governance|notify|media|console)_[a-z0-9_]+\.sql$",
    )
    .expect("migration name regex");
    let schema_ddl_re = Regex::new(r"(?i)\bcreate\s+schema\b").expect("create schema regex");
    let grant_schema_re =
        Regex::new(r"(?i)\bgrant\b[^;]*\bon\s+schema\b").expect("grant schema regex");
    let direct_obj_re = Regex::new(
        r"(?i)\bcreate\s+(?:or\s+replace\s+)?(?:unlogged\s+)?(?:table|type|function|view|sequence)\s+(?:if\s+not\s+exists\s+)?([a-z_][a-z0-9_]*)\.",
    )
    .expect("direct object regex");
    let on_obj_re = Regex::new(
        r"(?i)\bcreate\s+(?:unique\s+)?(?:index|trigger)\s+(?:if\s+not\s+exists\s+)?[^;]*?\bon\s+([a-z_][a-z0-9_]*)\.",
    )
    .expect("on object regex");

    let mut files: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("sql"))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();

    let mut violations = Vec::new();
    let mut prev_num: Option<u32> = None;

    for fname in &files {
        let Some(cap) = name_re.captures(fname) else {
            violations.push(format!("{fname}: invalid migration filename"));
            continue;
        };
        let num: u32 = cap.get(1).unwrap().as_str().parse().unwrap_or(0);
        let owner = cap.get(2).unwrap().as_str();
        if let Some(prev) = prev_num
            && num <= prev
        {
            violations.push(format!(
                "{fname}: migration number {num:04} not greater than {prev:04}"
            ));
        }
        prev_num = Some(num);

        let raw = fs::read_to_string(dir.join(fname)).unwrap_or_default();
        let cleaned: String = raw
            .lines()
            .map(|l| strip_line_comment(l, "--"))
            .collect::<Vec<_>>()
            .join("\n");

        if owner != "platform" && schema_ddl_re.is_match(&cleaned) {
            violations.push(format!("{fname}: create schema only allowed in platform"));
        }
        if owner != "platform" && grant_schema_re.is_match(&cleaned) {
            violations.push(format!(
                "{fname}: grant on schema only allowed in platform"
            ));
        }
        for c in direct_obj_re.captures_iter(&cleaned) {
            let schema = c.get(1).unwrap().as_str().to_ascii_lowercase();
            if schema != owner {
                violations.push(format!(
                    "{fname}: creates object in schema {schema}, expected {owner}"
                ));
            }
        }
        for c in on_obj_re.captures_iter(&cleaned) {
            let schema = c.get(1).unwrap().as_str().to_ascii_lowercase();
            if schema != owner {
                violations.push(format!(
                    "{fname}: creates index/trigger on schema {schema}, expected {owner}"
                ));
            }
        }
    }
    violations
}

fn check_kernel_deps(metadata: &Value) -> Vec<String> {
    let forbidden = ["tokio", "reqwest", "axum", "hyper"];
    let packages = metadata["packages"].as_array().expect("packages array");
    let Some(kernel) = packages.iter().find(|p| p["name"] == "kernel") else {
        return vec!["kernel package missing from cargo metadata".to_owned()];
    };
    let mut violations = Vec::new();
    let deps = kernel["dependencies"].as_array().cloned().unwrap_or_default();
    for dep in &deps {
        if !dep["kind"].is_null() {
            continue;
        }
        let name = dep["name"].as_str().unwrap_or("");
        if forbidden.contains(&name) {
            violations.push(format!("kernel: forbidden normal dependency {name}"));
        }
        if name == "sqlx" {
            if dep["uses_default_features"].as_bool() == Some(true) {
                violations.push(
                    "kernel: sqlx normal dependency must set default-features = false".to_owned(),
                );
            }
            if let Some(features) = dep["features"].as_array() {
                for feat in features.iter().filter_map(Value::as_str) {
                    if feat.starts_with("runtime-") || feat.starts_with("tls-") {
                        violations.push(format!(
                            "kernel: sqlx normal dependency enables forbidden feature {feat}"
                        ));
                    }
                }
            }
        }
    }
    violations
}

#[test]
fn allowed_dependencies() {
    let root = repo_root();
    let metadata = load_cargo_metadata(&root);
    let violations = check_allowed_dependencies(&metadata);
    assert!(
        violations.is_empty(),
        "dependency violations:\n{}",
        violations.join("\n")
    );
    let justfile = fs::read_to_string(root.join("justfile")).expect("read justfile");
    assert!(
        justfile.contains("archtest"),
        "justfile check-be must run cargo test -p archtest"
    );
}

#[test]
fn public_surface() {
    let modules_dir = repo_root().join("backend/crates/modules");
    let mut checked = 0usize;
    let mut violations = Vec::new();
    for entry in fs::read_dir(&modules_dir).expect("read modules dir").flatten() {
        let lib = entry.path().join("src/lib.rs");
        if lib.is_file() {
            checked += 1;
            violations.extend(check_public_surface_file(&lib));
        }
    }
    assert!(checked >= 2, "expected at least catalog and stats modules");
    assert!(
        violations.is_empty(),
        "public surface violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn sql_schema_ownership() {
    let modules_dir = repo_root().join("backend/crates/modules");
    let violations = check_sql_schema_dir(&modules_dir);
    assert!(
        violations.is_empty(),
        "SQL schema ownership violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn migration_naming() {
    let dir = repo_root().join("backend/migrations");
    let violations = check_migrations_dir(&dir);
    assert!(
        violations.is_empty(),
        "migration violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn no_http_in_kernel() {
    let metadata = load_cargo_metadata(&repo_root());
    let violations = check_kernel_deps(&metadata);
    assert!(
        violations.is_empty(),
        "kernel dependency violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn allowed_dependencies_rejects_fixture() {
    let bad = json!({
        "packages": [
            {
                "name": "catalog",
                "manifest_path": "/repo/backend/crates/modules/catalog/Cargo.toml",
                "dependencies": [{ "name": "stats", "kind": null }]
            },
            {
                "name": "library",
                "manifest_path": "/repo/backend/crates/modules/library/Cargo.toml",
                "dependencies": [{ "name": "server", "kind": null }]
            }
        ]
    });
    let violations = check_allowed_dependencies(&bad).join("\n");
    assert!(violations.contains("catalog") && violations.contains("stats"));
    assert!(violations.contains("library") && violations.contains("server"));
}

#[test]
fn public_surface_rejects_fixture() {
    let dir = temp_dir("pub");
    fs::create_dir_all(&dir).unwrap();
    let lib = dir.join("lib.rs");
    fs::write(
        &lib,
        "pub mod api;\npub mod secret;\npub fn leak() {}\npub use api::module;\n",
    )
    .unwrap();
    let violations = check_public_surface_file(&lib).join("\n");
    let _ = fs::remove_dir_all(&dir);
    assert!(violations.contains("secret"));
    assert!(violations.contains("leak"));
}

#[test]
fn sql_schema_rejects_fixture() {
    let dir = temp_dir("sql");
    let bad_dir = dir.join("stats/src");
    fs::create_dir_all(&bad_dir).unwrap();
    let file = bad_dir.join("bad.rs");
    fs::write(
        &file,
        concat!(
            "const Q: &str = \"select * from catalog.stories\";\n",
            "const J: &str = \"select * from platform.jobs\";\n",
        ),
    )
    .unwrap();
    let violations = check_sql_schema_dir(&dir).join("\n");
    let _ = fs::remove_dir_all(&dir);
    assert!(violations.contains("bad.rs:1") && violations.contains("catalog.stories"));
    assert!(violations.contains("bad.rs:2") && violations.contains("platform.jobs"));
}

#[test]
fn migration_naming_rejects_fixture() {
    let dir = temp_dir("mig");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("bad_name.sql"), "select 1;\n").unwrap();
    fs::write(
        dir.join("0005_stats_one.sql"),
        "create table catalog.oops (id int);\n",
    )
    .unwrap();
    fs::write(
        dir.join("0005_catalog_dup.sql"),
        "create schema rogue;\n",
    )
    .unwrap();
    let violations = check_migrations_dir(&dir).join("\n");
    let _ = fs::remove_dir_all(&dir);
    assert!(violations.contains("bad_name.sql"));
    assert!(violations.contains("0005_stats_one.sql") && violations.contains("catalog"));
    assert!(violations.contains("0005_catalog_dup.sql") && violations.contains("create schema"));
}

#[test]
fn kernel_io_rejects_fixture() {
    let bad = json!({
        "packages": [
            {
                "name": "kernel",
                "dependencies": [
                    {
                        "name": "tokio",
                        "kind": null,
                        "uses_default_features": false,
                        "features": []
                    },
                    {
                        "name": "sqlx",
                        "kind": null,
                        "uses_default_features": false,
                        "features": ["runtime-tokio", "tls-rustls"]
                    }
                ]
            }
        ]
    });
    let violations = check_kernel_deps(&bad).join("\n");
    assert!(violations.contains("tokio"));
    assert!(violations.contains("runtime-tokio"));
    assert!(violations.contains("tls-rustls"));
}
