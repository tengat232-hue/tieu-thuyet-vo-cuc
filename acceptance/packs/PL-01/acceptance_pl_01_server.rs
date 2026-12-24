//! Acceptance tests for PL-01 (parts, migrations, settings).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`).
#![allow(clippy::pedantic)]

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::Request;
use axum::routing::get;
use http_body_util::BodyExt;
use kernel::SystemClock;
use platform::jobs::{JobContext, JobError, JobHandlerDef};
use platform::testing::TestDb;
use platform::{AppState, Config, ModuleDef, Ports, Registry};
use serde_json::Value;
use tower::ServiceExt;
use url::Url;

const ORIGIN: &str = "https://thuvienvocuc.example";

fn config(origin: &str, extra: &[(&str, &str)]) -> Config {
    let mut map: HashMap<String, String> = extra
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    map.insert(
        "VOCUC_DATABASE_URL".to_owned(),
        "postgres://app:Dat4basePw@127.0.0.1:1/vocuc".to_owned(),
    );
    map.insert("VOCUC_PUBLIC_ORIGIN".to_owned(), origin.to_owned());
    Config::from_map(&map).expect("valid test config")
}

mod parts {
    use super::*;

    type HandlerFuture = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'static>>;

    fn ok(_ctx: JobContext, _payload: Value) -> HandlerFuture {
        Box::pin(async { Ok(()) })
    }

    const FIRST_JOBS: &[JobHandlerDef] = &[JobHandlerDef {
        kind: "alpha.first",
        handler: ok,
        timeout: Duration::from_secs(1),
    }];
    const SECOND_JOBS: &[JobHandlerDef] = &[JobHandlerDef {
        kind: "alpha.second",
        handler: ok,
        timeout: Duration::from_secs(1),
    }];

    const FIRST: ModuleDef = ModuleDef {
        name: "alpha",
        routes: |r| r.route("/alpha/first", get(|| async { "first" })),
        openapi: utoipa::openapi::OpenApi::default,
        jobs: FIRST_JOBS,
        subscriptions: &[],
        schedules: &[],
        error_codes: &["alpha.first_failed"],
        background: &[],
    };
    const SECOND: ModuleDef = ModuleDef {
        routes: |r| r.route("/alpha/second", get(|| async { "second" })),
        jobs: SECOND_JOBS,
        error_codes: &["alpha.second_failed"],
        ..FIRST
    };
    const PARTS: &[ModuleDef] = &[FIRST, SECOND];

    #[tokio::test]
    async fn two_parts_of_one_crate() {
        // The real list: every crate, each one after those it depends on.
        let real = server::modules::modules();
        let mut names: Vec<&str> = real.iter().map(|def| def.name).collect();
        names.dedup();
        let at = |name: &str| {
            names
                .iter()
                .position(|n| *n == name)
                .unwrap_or_else(|| panic!("{name} is missing in {names:?}"))
        };
        for (name, needs) in [
            ("governance", &[][..]),
            ("identity", &["governance"]),
            ("media", &["identity"]),
            ("catalog", &["media"]),
            ("library", &["catalog"]),
            ("community", &["catalog"]),
            ("stats", &["library", "community"]),
            ("discovery", &["stats"]),
            ("moderation", &["community"]),
            ("notify", &["moderation"]),
            ("console", &["stats", "moderation"]),
        ] {
            for need in needs {
                assert!(at(need) < at(name), "{need} comes before {name}: {names:?}");
            }
        }
        assert_eq!(
            names.len(),
            11,
            "parts of one crate stand together: {names:?}"
        );
        Registry::build(&real).expect("the real parts fit together");

        // Two parts of one crate, as a crate lists them. `ModuleDef` is `Copy`.
        let two: Vec<ModuleDef> = PARTS.to_vec();
        let registry = Registry::build(&two).expect("two parts of one crate fit together");
        let kinds: BTreeSet<&str> = registry.job_handlers().iter().map(|j| j.kind).collect();
        assert_eq!(kinds, BTreeSet::from(["alpha.first", "alpha.second"]));
        assert_eq!(
            registry.error_codes(),
            ["alpha.first_failed", "alpha.second_failed"]
        );

        let t = TestDb::new().await;
        let state = AppState {
            db: t.db.clone(),
            ports: Arc::new(Ports::default()),
            config: Arc::new(config(ORIGIN, &[])),
            clock: Arc::new(SystemClock),
            registry: Arc::new(registry),
        };
        let app = server::http::build_router(state, &two, axum::Router::new());
        for part in ["first", "second"] {
            let request = Request::get(format!("/api/v1/alpha/{part}"))
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), 200, "{part}");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(body, part.as_bytes());
        }

        // What a part answers until it is built.
        let error = platform::not_built("alpha.second");
        assert_eq!((error.status, error.code), (501, "server.not_built"));
        let cause = format!("{:#}", error.source.expect("names the part for the log"));
        assert!(cause.contains("alpha.second"), "{cause}");
    }
}

mod migrations {
    use super::*;

    #[tokio::test]
    async fn late_lower_number_runs() {
        let t = TestDb::new().await;
        assert!(server::KNOWN_MIGRATIONS.contains(&10), "0010 exists");
        // Undo 0005, as if the module that brings it is merged after the higher numbers.
        for sql in [
            "drop table platform.schedule_slots",
            "alter table platform.jobs drop column lost_runs",
            "delete from _sqlx_migrations where version = 5",
        ] {
            sqlx::query(sql).execute(t.db.pool()).await.unwrap();
        }
        let admin = std::env::var("VOCUC_TEST_DATABASE_URL").expect("test database URL");
        let mut url = Url::parse(&admin).unwrap();
        url.set_path(&format!("/{}", t.name()));
        let report = platform::migrate(url.as_str()).await.expect("migrates");
        assert_eq!(report.applied, [5]);
        let applied: Vec<i64> =
            sqlx::query_scalar("select version from _sqlx_migrations order by version")
                .fetch_all(t.db.pool())
                .await
                .unwrap();
        assert_eq!(applied, server::KNOWN_MIGRATIONS);
    }
}

mod config {
    use super::*;

    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    /// Settings that belong together: all or none.
    const GROUPS: &[&[(&str, &str)]] = &[
        &[
            ("VOCUC_REVALIDATE_URL", "http://web:3000/api/L3akUrl"),
            ("VOCUC_REVALIDATE_SECRET", "L3akRevalidate"),
            ("VOCUC_WARM_BASE_URL", "http://l3akwarm:8008"),
        ],
        &[
            ("VOCUC_SMTP_URL", "smtps://user:L3akSmtp@mail.example:465"),
            ("VOCUC_MAIL_FROM", "l3akfrom@mail.example"),
        ],
        &[
            ("VOCUC_TELEGRAM_TOKEN", "123:L3akTelegram"),
            ("VOCUC_TELEGRAM_CHAT", "-100424242"),
        ],
    ];

    /// `vocuc check` with these settings: exit code and error output. The database does not
    /// answer, so it always fails; the question is why.
    fn check(settings: &[(&str, &str)]) -> (Option<i32>, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_vocuc"))
            .arg("check")
            .env_clear()
            .env(
                "VOCUC_DATABASE_URL",
                "postgres://app:Dat4basePw@127.0.0.1:1/vocuc",
            )
            .env("VOCUC_PUBLIC_ORIGIN", ORIGIN)
            .envs(settings.iter().copied())
            .output()
            .expect("run vocuc");
        let all = [out.stdout, out.stderr].concat();
        (
            out.status.code(),
            String::from_utf8_lossy(&all).into_owned(),
        )
    }

    fn no_value_in(text: &str, settings: &[(&str, &str)]) {
        for (name, value) in settings {
            assert!(!text.contains(value), "the value of {name} is in: {text}");
        }
        assert!(!text.contains("Dat4basePw"), "{text}");
    }

    #[tokio::test]
    async fn pairs_checked() {
        for group in GROUPS {
            // Every choice of some but not all settings of the group.
            for choice in 1..(1_usize << group.len()) - 1 {
                let (set, unset): (Vec<_>, Vec<_>) =
                    (0..group.len()).partition(|i| choice & (1 << i) != 0);
                let set: Vec<_> = set.into_iter().map(|i| group[i]).collect();
                let (code, text) = check(&set);
                assert_eq!(code, Some(1), "{set:?}: {text}");
                for i in unset {
                    let missing = group[i].0;
                    assert!(
                        text.contains(&format!("{missing}: ")),
                        "must name {missing}: {text}"
                    );
                }
                no_value_in(&text, &set);
            }
        }

        // Complete settings start, and no secret can be printed.
        let mut all: Vec<(&str, &str)> = GROUPS.concat();
        all.extend([
            ("VOCUC_TURNSTILE_SECRET", "L3akTurnstile"),
            ("VOCUC_COOKIE_KEY", KEY),
            ("VOCUC_MFA_KEY", KEY),
            ("VOCUC_MEDIA_DIR", "/var/lib/vocuc/media"),
        ]);
        let (_, text) = check(&all);
        for (name, _) in &all {
            assert!(!text.contains(name), "nothing is wrong with {name}: {text}");
        }
        no_value_in(&text, &all);
        let full = super::config(ORIGIN, &all);
        let shown = format!("{full:?} {full:#?}");
        for secret in [
            "L3akRevalidate",
            "L3akSmtp",
            "L3akTelegram",
            "L3akTurnstile",
            KEY,
        ] {
            assert!(!shown.contains(secret), "{secret} leaked in {shown}");
        }
        assert!(!shown.contains("17, 34, 51"), "key bytes leaked in {shown}");
        let key = full.cookie_key.as_ref().expect("the key is read").expose();
        assert_eq!((key.len(), key[0], key[1], key[31]), (32, 0x00, 0x11, 0xff));

        // A key is exactly 32 bytes in hexadecimal.
        for bad in [&KEY[..62], &format!("{KEY}00"), &KEY.replace('0', "g")] {
            for name in ["VOCUC_COOKIE_KEY", "VOCUC_MFA_KEY"] {
                let (code, text) = check(&[(name, bad)]);
                assert_eq!(code, Some(1));
                assert!(text.contains(&format!("{name}: ")), "{text}");
                no_value_in(&text, &[(name, bad)]);
            }
        }

        // Without a key the captcha refuses everybody on the real site, and only there.
        let ip = "203.0.113.7".parse().unwrap();
        for (origin, accepts) in [
            (ORIGIN, false),
            ("http://thuvienvocuc.example", false),
            ("http://localhost:3000", true),
            ("http://127.0.0.1:3000", true),
        ] {
            let ports = Ports::from_config(&super::config(origin, &[]));
            let verified = ports.captcha.verify("any token", ip).await;
            assert_eq!(verified, Ok(accepts), "{origin}");
        }
    }
}
