//! CLI modes: serve, worker, migrate, openapi, check (BACKEND §9).

use std::sync::Arc;
use std::time::Duration;

use kernel::SystemClock;
use platform::jobs::{WorkerOptions, builtin_schedules, run_scheduler, run_worker};
use platform::{AppState, BackgroundTasks, Config, Db, Ports, Registry};
use tokio_util::sync::CancellationToken;

use crate::modules::MODULES;

fn cache_tags_json() -> String {
    serde_json::to_string_pretty(&kernel::CacheTag::all_patterns())
        .unwrap_or_else(|_| "[]".to_owned())
}

fn error_codes_json() -> anyhow::Result<String> {
    let registry = Registry::build(MODULES).map_err(anyhow::Error::from)?;
    let mut codes: Vec<&'static str> = registry.error_codes();
    codes.sort_unstable();
    codes.dedup();
    Ok(serde_json::to_string_pretty(&codes)?)
}

fn openapi_json() -> String {
    let mut doc = utoipa::openapi::OpenApiBuilder::new()
        .info(
            utoipa::openapi::InfoBuilder::new()
                .title("Tiểu Thuyết Vô Cực API")
                .version(env!("CARGO_PKG_VERSION"))
                .build(),
        )
        .build();
    doc.openapi = utoipa::openapi::OpenApiVersion::Version31;
    for module in MODULES {
        doc.merge((module.openapi)());
    }
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_owned())
}

async fn state_from_config(config: Config) -> anyhow::Result<AppState> {
    let db = Db::connect(&config).await?;
    let registry = Registry::build(MODULES).map_err(anyhow::Error::from)?;
    Ok(AppState {
        ports: Arc::new(Ports::from_config(&config)),
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        registry: Arc::new(registry),
        db,
    })
}

/// How long `serve` waits for module background tasks after the HTTP drain (M0-31 contract).
const BACKGROUND_GRACE: Duration = Duration::from_secs(10);

fn shutdown_token() -> CancellationToken {
    let token = CancellationToken::new();
    let signal = token.clone();
    tokio::spawn(async move {
        let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("sigterm handler");
        tokio::select! {
            _ = sigterm.recv() => {},
            _ = tokio::signal::ctrl_c() => {},
        }
        signal.cancel();
    });
    token
}

async fn serve() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    platform::init_telemetry(&config.log_level);
    let bind = config.bind;
    let state = state_from_config(config).await?;
    let mut extra = axum::Router::new();
    if cfg!(debug_assertions) && std::env::var("VOCUC_ENABLE_TEST_ROUTES").is_ok_and(|v| v == "1") {
        extra = extra.route(
            "/__test/slow",
            axum::routing::get(
                |axum::extract::Query(q): axum::extract::Query<
                    std::collections::HashMap<String, String>,
                >| async move {
                    let ms: u64 = q.get("ms").and_then(|v| v.parse().ok()).unwrap_or(0);
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    axum::Json(serde_json::json!({ "status": "ok" }))
                },
            ),
        );
    }
    let background = BackgroundTasks::start(MODULES, &state);
    let app = crate::http::build_router(state, MODULES, extra);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let token = shutdown_token();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move { token.cancelled().await })
    .await?;
    // After the HTTP drain, so work handed over by the last requests is still flushed.
    for task in background.stop(BACKGROUND_GRACE).await {
        tracing::warn!(task, "background task did not stop in time; aborted");
    }
    Ok(())
}

async fn worker() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    platform::init_telemetry(&config.log_level);
    let state = state_from_config(config).await?;
    let token = shutdown_token();
    let mut schedules = state.registry.schedules();
    schedules.extend(builtin_schedules());
    let scheduler_task = tokio::spawn(run_scheduler(
        state.db.clone(),
        schedules,
        Arc::clone(&state.clock),
        token.clone(),
    ));
    run_worker(
        state.db.clone(),
        state.registry.job_handlers(),
        WorkerOptions::default(),
        token,
    )
    .await;
    let _ = scheduler_task.await;
    Ok(())
}

async fn check() -> i32 {
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("check failed: {e}");
            return 1;
        }
    };
    let db = match Db::connect(&config).await {
        Ok(db) => db,
        Err(e) => {
            eprintln!("check failed: {e}");
            return 1;
        }
    };
    if db.ping().await.is_err() {
        eprintln!("check failed: database unreachable");
        return 1;
    }
    let applied: Result<Vec<i64>, _> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(db.pool())
            .await;
    match applied {
        Ok(versions) if crate::KNOWN_MIGRATIONS.iter().all(|v| versions.contains(v)) => {
            println!("check ok");
            0
        }
        _ => {
            eprintln!("check failed: pending migrations");
            1
        }
    }
}

/// Entry point; returns the process exit code.
pub async fn run(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("serve") => report(serve().await),
        Some("worker") => report(worker().await),
        Some("migrate") => {
            let config = match Config::from_env() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            };
            let url = config.database_migrator_url.as_ref().map_or_else(
                || config.database_url.expose().clone(),
                |s| s.expose().clone(),
            );
            match platform::migrate(&url).await {
                Ok(report) => {
                    println!("applied migrations: {:?}", report.applied);
                    0
                }
                Err(e) => {
                    eprintln!("migrate failed: {e}");
                    1
                }
            }
        }
        Some("openapi") => {
            println!("{}", openapi_json());
            0
        }
        Some("cache-tags") => {
            if args.get(2).map(String::as_str) != Some("--json") {
                eprintln!("usage: vocuc cache-tags --json");
                return 2;
            }
            println!("{}", cache_tags_json());
            0
        }
        Some("error-codes") => {
            if args.get(2).map(String::as_str) != Some("--json") {
                eprintln!("usage: vocuc error-codes --json");
                return 2;
            }
            match error_codes_json() {
                Ok(out) => {
                    println!("{out}");
                    0
                }
                Err(e) => {
                    eprintln!("error-codes failed: {e:#}");
                    1
                }
            }
        }
        Some("check") => check().await,
        Some("seed") => seed(&args[2..]).await,
        Some("publish") => report(publish(&args[2..]).await),
        _ => {
            eprintln!(
                "usage: vocuc <serve|worker|migrate|openapi|cache-tags --json|error-codes --json|check|seed --test-data|publish --story <slug> --title <title> --file <path.txt>>"
            );
            2
        }
    }
}

fn report(result: anyhow::Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e:#}");
            1
        }
    }
}

async fn seed(args: &[String]) -> i32 {
    if !args.iter().any(|a| a == "--test-data") {
        eprintln!(
            "usage: vocuc seed --test-data [--stories N] [--chapters N] [--words N] [--seed N] [--force-append]"
        );
        return 2;
    }
    let num = |flag: &str, default: usize| -> usize {
        args.windows(2)
            .find(|w| w[0] == flag)
            .and_then(|w| w[1].parse().ok())
            .unwrap_or(default)
    };
    let config = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let origin = config.public_origin.to_string();
    let db = match Db::connect(&config).await {
        Ok(db) => db,
        Err(e) => {
            eprintln!("seed failed: {e:#}");
            return 1;
        }
    };
    let opts = catalog::api::SeedOptions {
        stories: num("--stories", 500),
        chapters: num("--chapters", 100),
        words: num("--words", 3000),
        seed: num("--seed", 42) as u64,
        public_origin: origin,
        force_append: args.iter().any(|a| a == "--force-append"),
        manifest_path: std::path::PathBuf::from("seed-manifest.json"),
    };
    match catalog::api::seed_test_data(&db, &opts).await {
        Ok(report) => {
            println!(
                "seeded {} stories, {} chapters",
                report.stories, report.chapters
            );
            0
        }
        Err(e) if e.status == 403 || e.status == 409 || e.status == 422 => {
            eprintln!("seed refused: {e}");
            2
        }
        Err(e) => {
            eprintln!("seed failed: {e}");
            1
        }
    }
}

async fn publish(args: &[String]) -> anyhow::Result<()> {
    let mut slug = None;
    let mut title = None;
    let mut file = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--story" => {
                slug = args.get(i + 1).cloned();
                i += 2;
            }
            "--title" => {
                title = args.get(i + 1).cloned();
                i += 2;
            }
            "--file" => {
                file = args.get(i + 1).cloned();
                i += 2;
            }
            other => anyhow::bail!("unknown publish argument: {other}"),
        }
    }
    let slug = slug.ok_or_else(|| anyhow::anyhow!("--story required"))?;
    let title = title.ok_or_else(|| anyhow::anyhow!("--title required"))?;
    let file = file.ok_or_else(|| anyhow::anyhow!("--file required"))?;
    let text = std::fs::read_to_string(&file)?;
    let mut counter = 0_u64;
    let content = kernel::BlockDocument::from_plain_text(&text, || {
        counter += 1;
        kernel::ParagraphId::new(format!("p{counter}"))
    });
    let config = Config::from_env()?;
    let state = state_from_config(config).await?;
    let mut conn = state.db.pool().acquire().await?;
    let story = catalog::api::public_story_by_slug(&mut conn, &slug)
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(|| anyhow::anyhow!("catalog.story_not_found"))?;
    drop(conn);
    let ctx = kernel::Ctx {
        actor: kernel::Actor::Guest { device: None },
        request_id: kernel::RequestId("cli-publish".to_owned()),
        now: kernel::Timestamp::now(),
    };
    let registry = platform::Registry::build(MODULES).map_err(anyhow::Error::from)?;
    let (chapter, event_id) = platform::with_tx(&state.db, |conn| {
        Box::pin(async move {
            catalog::api::publish_new_chapter_with_event(
                conn, &ctx, &registry, story.id, &title, content,
            )
            .await
        })
    })
    .await
    .map_err(anyhow::Error::from)?;
    println!(
        "{}",
        serde_json::json!({
            "chapterId": chapter.id.to_string(),
            "number": chapter.number.unwrap_or(0),
            "eventId": event_id.to_string(),
        })
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_tags_and_error_codes_emit_valid_json() {
        let tags: Vec<String> = serde_json::from_str(&cache_tags_json()).expect("valid tags JSON");
        assert!(tags.contains(&"story:{uuid}".to_owned()));
        assert!(tags.contains(&"home".to_owned()));
        assert_eq!(tags.len(), kernel::CacheTag::all_patterns().len());

        let raw_codes = error_codes_json().expect("error codes JSON");
        let codes: Vec<String> = serde_json::from_str(&raw_codes).expect("valid codes JSON");
        assert!(codes.contains(&"catalog.story_not_found".to_owned()));
        let mut sorted = codes.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(codes, sorted);
    }

    #[tokio::test]
    async fn cli_dispatches_cache_tags_and_error_codes() {
        assert_eq!(
            run(&[
                "vocuc".to_owned(),
                "cache-tags".to_owned(),
                "--json".to_owned()
            ])
            .await,
            0
        );
        assert_eq!(run(&["vocuc".to_owned(), "cache-tags".to_owned()]).await, 2);
        assert_eq!(
            run(&[
                "vocuc".to_owned(),
                "error-codes".to_owned(),
                "--json".to_owned()
            ])
            .await,
            0
        );
        assert_eq!(
            run(&["vocuc".to_owned(), "error-codes".to_owned()]).await,
            2
        );
    }
}
