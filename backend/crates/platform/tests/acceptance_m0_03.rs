//! Acceptance tests for M0-03 (platform: configuration from the environment
//! and JSON telemetry).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must
//! not change this file. CI installs it from `acceptance/packs/M0-03/` and
//! checks that every test below runs and passes.
//!
//! Required in `backend/crates/platform/Cargo.toml` [dev-dependencies]:
//! serde_json, tracing.
#![allow(clippy::pedantic)]

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use platform::{Config, ConfigError, Mode, Secret};

/// The M0 variable set (BACKEND §8 + this spec), in any order. Later releases add more.
const M0_VARIABLES: [&str; 13] = [
    "VOCUC_MODE",
    "VOCUC_BIND",
    "VOCUC_DATABASE_URL",
    "VOCUC_DATABASE_MIGRATOR_URL",
    "VOCUC_DB_POOL",
    "VOCUC_PUBLIC_ORIGIN",
    "VOCUC_TRUSTED_PROXY",
    "VOCUC_REVALIDATE_URL",
    "VOCUC_REVALIDATE_SECRET",
    "VOCUC_WARM_BASE_URL",
    "VOCUC_STATS_FLUSH_SECS",
    "VOCUC_LOG_LEVEL",
    "VOCUC_SWAGGER_UI",
];

const SECRET_VARIABLES: [&str; 3] = [
    "VOCUC_DATABASE_URL",
    "VOCUC_DATABASE_MIGRATOR_URL",
    "VOCUC_REVALIDATE_SECRET",
];

fn repo_root() -> PathBuf {
    std::env::var_os("VOCUC_REPO_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
        PathBuf::from,
    )
}

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn minimal() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "VOCUC_DATABASE_URL",
            "postgres://app:pw@127.0.0.1:5432/vocuc",
        ),
        ("VOCUC_PUBLIC_ORIGIN", "https://thuvienvocuc.duckdns.org"),
    ]
}

fn with(extra: &[(&'static str, &'static str)]) -> HashMap<String, String> {
    let mut v = minimal();
    for &(k, val) in extra {
        v.retain(|(k2, _)| *k2 != k);
        v.push((k, val));
    }
    map(&v)
}

fn ok(m: &HashMap<String, String>) -> Config {
    Config::from_map(m).unwrap_or_else(|e| panic!("expected Ok, got problems {:?}", e.problems))
}

fn problems(m: &HashMap<String, String>) -> Vec<String> {
    match Config::from_map(m) {
        Ok(_) => panic!("expected an error for {m:?}"),
        Err(e) => e.problems,
    }
}

/// Which variables a problem list names; each problem must name exactly one.
fn named(ps: &[String]) -> Vec<&'static str> {
    ps.iter()
        .map(|p| {
            let hits: Vec<&str> = M0_VARIABLES
                .iter()
                .copied()
                .filter(|v| {
                    // whole-word match, so VOCUC_DATABASE_URL does not match ..._MIGRATOR_URL
                    p.match_indices(v).any(|(i, _)| {
                        let after = p[i + v.len()..].chars().next();
                        !matches!(after, Some(c) if c.is_ascii_alphanumeric() || c == '_')
                    })
                })
                .collect();
            assert_eq!(
                hits.len(),
                1,
                "problem {p:?} must name exactly one variable"
            );
            hits[0]
        })
        .collect()
}

mod config {
    use super::*;

    #[test]
    fn variables_const_is_exact() {
        let got: BTreeSet<&str> = Config::VARIABLES.iter().copied().collect();
        let want: BTreeSet<&str> = M0_VARIABLES.iter().copied().collect();
        assert!(got.is_superset(&want), "missing: {:?}", &want - &got);
        assert_eq!(Config::VARIABLES.len(), got.len(), "no duplicates");
    }

    #[test]
    fn reports_all_problems() {
        let ps = problems(&map(&[("VOCUC_PUBLIC_ORIGIN", "not a url")]));
        let mut n = named(&ps);
        n.sort_unstable();
        assert_eq!(n, ["VOCUC_DATABASE_URL", "VOCUC_PUBLIC_ORIGIN"]);

        let ps = problems(&map(&[
            ("VOCUC_PUBLIC_ORIGIN", "ftp://x.y"),
            ("VOCUC_MODE", "daemon"),
            ("VOCUC_BIND", "nowhere"),
            ("VOCUC_DB_POOL", "lots"),
            ("VOCUC_TRUSTED_PROXY", "10.0.0"),
            ("VOCUC_REVALIDATE_URL", "::"),
            ("VOCUC_WARM_BASE_URL", "localhost:3000"),
            ("VOCUC_STATS_FLUSH_SECS", "0"),
            ("VOCUC_SWAGGER_UI", "yes"),
        ]));
        let mut n = named(&ps);
        n.sort_unstable();
        let mut want = vec![
            "VOCUC_DATABASE_URL",
            "VOCUC_PUBLIC_ORIGIN",
            "VOCUC_MODE",
            "VOCUC_BIND",
            "VOCUC_DB_POOL",
            "VOCUC_TRUSTED_PROXY",
            "VOCUC_REVALIDATE_URL",
            "VOCUC_WARM_BASE_URL",
            "VOCUC_STATS_FLUSH_SECS",
            "VOCUC_SWAGGER_UI",
        ];
        want.sort_unstable();
        assert_eq!(n, want, "one problem per variable, every one reported");

        let e = Config::from_map(&map(&[])).unwrap_err();
        let shown = e.to_string();
        assert!(
            shown.contains("VOCUC_DATABASE_URL") && shown.contains("VOCUC_PUBLIC_ORIGIN"),
            "{shown}"
        );
    }

    #[test]
    fn defaults_applied() {
        let c = ok(&with(&[]));
        assert!(matches!(c.mode, Mode::Serve));
        assert_eq!(c.bind, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(c.db_pool_size, 10);
        assert_eq!(c.stats_flush_secs, 60);
        assert_eq!(c.log_level, "info");
        assert!(!c.swagger_ui);
        assert!(c.database_migrator_url.is_none());
        assert!(c.trusted_proxy.is_none());
        assert!(c.revalidate_url.is_none());
        assert!(c.revalidate_secret.is_none());
        assert!(c.warm_base_url.is_none());
        assert_eq!(
            c.database_url.expose(),
            "postgres://app:pw@127.0.0.1:5432/vocuc"
        );

        let w = ok(&with(&[("VOCUC_MODE", "worker")]));
        assert!(matches!(w.mode, Mode::Worker));
        assert_eq!(w.db_pool_size, 4, "ALGORITHMS §2: worker pool 4");
        let c = ok(&with(&[("VOCUC_MODE", "cli")]));
        assert!(matches!(c.mode, Mode::Cli));

        let w = ok(&with(&[("VOCUC_MODE", "worker"), ("VOCUC_DB_POOL", "7")]));
        assert_eq!(
            w.db_pool_size, 7,
            "an explicit value wins over the mode default"
        );
    }

    #[test]
    fn all_values_parsed() {
        let c = ok(&with(&[
            ("VOCUC_MODE", "serve"),
            ("VOCUC_BIND", "127.0.0.1:9090"),
            (
                "VOCUC_DATABASE_MIGRATOR_URL",
                "postgres://mig:pw@127.0.0.1:5432/vocuc",
            ),
            ("VOCUC_DB_POOL", "12"),
            ("VOCUC_PUBLIC_ORIGIN", "http://localhost:3000"),
            ("VOCUC_TRUSTED_PROXY", "172.18.0.1"),
            ("VOCUC_REVALIDATE_URL", "http://web:3000/api/revalidate"),
            ("VOCUC_REVALIDATE_SECRET", "s"),
            ("VOCUC_WARM_BASE_URL", "http://web:3000"),
            ("VOCUC_STATS_FLUSH_SECS", "1"),
            ("VOCUC_LOG_LEVEL", "info,sqlx=warn"),
            ("VOCUC_SWAGGER_UI", "true"),
        ]));
        assert_eq!(c.bind, "127.0.0.1:9090".parse().unwrap());
        assert_eq!(c.db_pool_size, 12);
        assert_eq!(c.public_origin.as_str(), "http://localhost:3000/");
        assert_eq!(c.trusted_proxy, Some("172.18.0.1".parse().unwrap()));
        assert_eq!(
            c.revalidate_url.as_ref().map(|u| u.as_str()),
            Some("http://web:3000/api/revalidate")
        );
        assert_eq!(
            c.revalidate_secret.as_ref().map(|s| s.expose().as_str()),
            Some("s")
        );
        assert_eq!(
            c.warm_base_url.as_ref().map(|u| u.as_str()),
            Some("http://web:3000/")
        );
        assert_eq!(c.stats_flush_secs, 1);
        assert_eq!(c.log_level, "info,sqlx=warn");
        assert!(c.swagger_ui);
        assert_eq!(
            c.database_migrator_url
                .as_ref()
                .map(|s| s.expose().as_str()),
            Some("postgres://mig:pw@127.0.0.1:5432/vocuc")
        );
        let v6 = ok(&with(&[
            ("VOCUC_TRUSTED_PROXY", "::1"),
            ("VOCUC_BIND", "[::]:8080"),
        ]));
        assert_eq!(v6.trusted_proxy, Some("::1".parse().unwrap()));
    }

    #[test]
    fn invalid_bool_reported() {
        assert!(!ok(&with(&[("VOCUC_SWAGGER_UI", "false")])).swagger_ui);
        assert!(ok(&with(&[("VOCUC_SWAGGER_UI", "true")])).swagger_ui);
        for bad in ["yes", "no", "1", "0", "TRUE", "False", "on", " true"] {
            let ps = problems(&with(&[("VOCUC_SWAGGER_UI", bad)]));
            assert_eq!(
                named(&ps),
                ["VOCUC_SWAGGER_UI"],
                "{bad:?} must be reported, not defaulted"
            );
        }
    }

    #[test]
    fn invalid_numbers_reported() {
        for (var, bad) in [
            ("VOCUC_DB_POOL", "0"),
            ("VOCUC_DB_POOL", "-1"),
            ("VOCUC_DB_POOL", "abc"),
            ("VOCUC_DB_POOL", "10.5"),
            ("VOCUC_DB_POOL", "4294967296"),
            ("VOCUC_STATS_FLUSH_SECS", "0"),
            ("VOCUC_STATS_FLUSH_SECS", "-5"),
            ("VOCUC_STATS_FLUSH_SECS", "1m"),
            ("VOCUC_BIND", "8080"),
            ("VOCUC_BIND", "0.0.0.0:99999"),
            ("VOCUC_TRUSTED_PROXY", "nginx"),
            ("VOCUC_MODE", "Serve"),
        ] {
            let ps = problems(&with(&[(var, bad)]));
            assert_eq!(named(&ps), [var], "{var}={bad:?}");
        }
    }

    #[test]
    fn public_origin_rules() {
        for good in [
            "https://thuvienvocuc.duckdns.org",
            "https://a.b/",
            "http://localhost:3000",
            "http://127.0.0.1:8080",
        ] {
            ok(&with(&[("VOCUC_PUBLIC_ORIGIN", good)]));
        }
        for bad in [
            "not a url",
            "ftp://x.y",
            "https://x.y/path",
            "https://x.y?q=1",
            "https://x.y#f",
            "//x.y",
            "x.y",
            "https://user:pw@x.y",
        ] {
            let ps = problems(&with(&[("VOCUC_PUBLIC_ORIGIN", bad)]));
            assert_eq!(named(&ps), ["VOCUC_PUBLIC_ORIGIN"], "{bad:?}");
        }
    }

    #[test]
    fn service_urls_must_be_http() {
        for var in ["VOCUC_REVALIDATE_URL", "VOCUC_WARM_BASE_URL"] {
            ok(&with(&[(var, "http://web:3000")]));
            ok(&with(&[(var, "https://web.internal/x")]));
            for bad in ["localhost:3000", "ftp://web", "web:3000/x", "/relative"] {
                let ps = problems(&with(&[(var, bad)]));
                assert_eq!(named(&ps), [var], "{var}={bad:?}");
            }
        }
    }

    #[test]
    fn empty_value_is_unset() {
        let c = ok(&with(&[
            ("VOCUC_REVALIDATE_SECRET", ""),
            ("VOCUC_DB_POOL", ""),
            ("VOCUC_SWAGGER_UI", ""),
        ]));
        assert!(c.revalidate_secret.is_none());
        assert_eq!(c.db_pool_size, 10);
        assert!(!c.swagger_ui);
        let ps = problems(&with(&[("VOCUC_DATABASE_URL", "")]));
        assert_eq!(
            named(&ps),
            ["VOCUC_DATABASE_URL"],
            "an empty required variable is missing"
        );
    }

    #[test]
    fn secrets_redacted_in_debug() {
        let c = ok(&with(&[
            (
                "VOCUC_DATABASE_URL",
                "postgres://app:Sup3rS3cretPw@db:5432/vocuc",
            ),
            (
                "VOCUC_DATABASE_MIGRATOR_URL",
                "postgres://mig:M1grat0rPw@db:5432/vocuc",
            ),
            ("VOCUC_REVALIDATE_SECRET", "R3validateK3y"),
        ]));
        let dbg = format!("{c:?}");
        let pretty = format!("{c:#?}");
        for secret in ["Sup3rS3cretPw", "M1grat0rPw", "R3validateK3y"] {
            assert!(
                !dbg.contains(secret) && !pretty.contains(secret),
                "{secret} leaked in {dbg}"
            );
        }
        let s = Secret::new(String::from("hunter2"));
        assert_eq!(format!("{s:?}"), "***");
        assert_eq!(format!("{s}"), "***");
        assert_eq!(s.expose(), "hunter2");
    }

    #[test]
    fn problems_never_print_values() {
        let e: ConfigError = Config::from_map(&map(&[
            ("VOCUC_DB_POOL", "V4lueThatMustNotLeak"),
            ("VOCUC_PUBLIC_ORIGIN", "https://Or1ginNoLeak.example/p4th"),
            ("VOCUC_SWAGGER_UI", "Sw4ggerNoLeak"),
        ]))
        .unwrap_err();
        let all = format!("{e} {e:?} {:?}", e.problems);
        for v in [
            "V4lueThatMustNotLeak",
            "Or1ginNoLeak",
            "p4th",
            "Sw4ggerNoLeak",
        ] {
            assert!(!all.contains(v), "value {v} printed: {all}");
        }
    }

    #[test]
    fn env_example_matches_fields() {
        let path = repo_root().join("deploy/env.example");
        let text = std::fs::read_to_string(&path).expect("deploy/env.example exists");
        let lines: Vec<&str> = text.lines().collect();
        let mut seen = Vec::new();
        let mut example = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line
                .split_once('=')
                .unwrap_or_else(|| panic!("line {}: not NAME=value: {line}", i + 1));
            assert!(
                i > 0 && lines[i - 1].trim_start().starts_with('#'),
                "{k}: needs a one-line comment above it"
            );
            seen.push(k.to_owned());
            example.insert(k.to_owned(), v.to_owned());
        }
        let set: BTreeSet<&str> = seen.iter().map(String::as_str).collect();
        assert_eq!(set.len(), seen.len(), "duplicate variable in env.example");
        let want: BTreeSet<&str> = Config::VARIABLES.iter().copied().collect();
        assert_eq!(
            set, want,
            "env.example and Config::VARIABLES must list the same variables"
        );
        for s in SECRET_VARIABLES {
            assert_eq!(
                example[s], "",
                "{s} is a secret: leave it empty in env.example"
            );
        }
        // The safe examples must be accepted once the secrets are filled in.
        let mut m = example.clone();
        m.insert(
            "VOCUC_DATABASE_URL".into(),
            "postgres://app:x@127.0.0.1:5432/vocuc".into(),
        );
        ok(&m);
    }
}

mod telemetry {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use serde_json::Value;

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);

    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn capture(level: &str, f: impl FnOnce()) -> Vec<Value> {
        let buf = Buf::default();
        let w = buf.clone();
        let sub = platform::json_subscriber(level, move || w.clone());
        tracing::subscriber::with_default(sub, f);
        let bytes = buf.0.lock().unwrap().clone();
        let text = String::from_utf8(bytes).expect("UTF-8 output");
        text.lines()
            .map(|l| {
                serde_json::from_str(l).unwrap_or_else(|e| panic!("not a JSON line ({e}): {l}"))
            })
            .collect()
    }

    #[test]
    fn emits_json_line() {
        let lines = capture("info", || {
            tracing::info!(target: "acc_m0_03", user_count = 3, "xin chào");
        });
        assert_eq!(lines.len(), 1, "{lines:?}");
        let l = &lines[0];
        assert_eq!(l["level"], "INFO");
        assert_eq!(l["target"], "acc_m0_03");
        assert_eq!(l["message"], "xin chào", "message is a top-level field");
        assert_eq!(l["user_count"], 3, "event fields are top-level");
        let ts = l["timestamp"].as_str().expect("timestamp string");
        assert!(
            ts.len() >= 20 && ts.as_bytes()[4] == b'-' && ts.contains('T'),
            "RFC 3339 timestamp: {ts}"
        );
    }

    #[test]
    fn span_fields_included() {
        let lines = capture("info", || {
            let span = tracing::info_span!("request", request_id = "r-42");
            let _g = span.enter();
            tracing::warn!(target: "acc_m0_03", "inside");
        });
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0]["span"]["name"], "request");
        assert_eq!(lines[0]["span"]["request_id"], "r-42");
    }

    #[test]
    fn init_installs_global_subscriber() {
        platform::init_telemetry("info");
        // A fresh thread has no scoped subscriber, so it sees the global one.
        let installed = std::thread::spawn(|| {
            tracing::dispatcher::get_default(|d| !d.is::<tracing::subscriber::NoSubscriber>())
        })
        .join()
        .unwrap();
        assert!(installed, "init_telemetry installs a global subscriber");
        platform::init_telemetry("debug"); // a second call must not panic
    }

    #[test]
    fn level_filters() {
        let lines = capture("warn", || {
            tracing::info!(target: "acc_m0_03", "dropped");
            tracing::debug!(target: "acc_m0_03", "dropped");
            tracing::error!(target: "acc_m0_03", "kept");
        });
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["message"], "kept");

        let lines = capture("info,acc_quiet=error", || {
            tracing::info!(target: "acc_quiet", "dropped");
            tracing::info!(target: "acc_loud", "kept");
        });
        let msgs: Vec<&Value> = lines.iter().map(|l| &l["message"]).collect();
        assert_eq!(
            msgs,
            [&Value::from("kept")],
            "directive syntax (EnvFilter) is honoured"
        );
    }
}
