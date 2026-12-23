//! CLI modes: serve, worker, migrate, openapi, cache-tags, error-codes, check (BACKEND §9).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use kernel::{AppError, SystemClock};
use platform::jobs::{WorkerOptions, builtin_schedules, run_scheduler, run_worker_with_ports};
use platform::{AppState, BackgroundTasks, Config, Db, Ports, Registry};
use tokio_util::sync::CancellationToken;

use crate::modules::MODULES;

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

/// Every error code a module declares, sorted, for the frontend contract check (INTEGRATION §8.2).
fn print_error_codes() -> anyhow::Result<()> {
    let mut codes = Registry::build(MODULES)?.error_codes();
    codes.sort_unstable();
    println!("{}", serde_json::json!(codes));
    Ok(())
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

/// How long `serve` waits for open requests after the shutdown signal.
const DRAIN_GRACE: Duration = Duration::from_secs(10);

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
    let closing = CancellationToken::new();
    let app = crate::http::build_closable_router(state, MODULES, extra, closing.clone());
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let token = shutdown_token();
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(token.clone().cancelled_owned())
    .into_future();
    let grace_over = async {
        token.cancelled().await;
        tokio::time::sleep(DRAIN_GRACE).await;
    };
    // A client that never finishes its request must not keep the server from its last work.
    tokio::select! {
        result = server => result?,
        () = grace_over => tracing::warn!("open connections did not end in time; closing them"),
    }
    closing.cancel();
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
    run_worker_with_ports(
        state.db.clone(),
        Arc::clone(&state.ports),
        state.registry.job_handlers(),
        WorkerOptions::default(),
        token,
    )
    .await;
    let _ = scheduler_task.await;
    Ok(())
}

async fn check() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let db = Db::connect(&config).await?;
    db.ping().await.context("database unreachable")?;
    let applied: Vec<i64> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(db.pool())
            .await
            .context("cannot read the applied migrations")?;
    anyhow::ensure!(
        crate::KNOWN_MIGRATIONS.iter().all(|v| applied.contains(v)),
        "pending migrations"
    );
    println!("check ok");
    Ok(())
}

async fn migrate() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    let url = config
        .database_migrator_url
        .as_ref()
        .unwrap_or(&config.database_url);
    let report = platform::migrate(url.expose())
        .await
        .context("migrate failed")?;
    println!("applied migrations: {:?}", report.applied);
    Ok(())
}

/// The error and its whole chain of causes, for stderr. Never use the `Debug` form.
fn chain(error: AppError) -> String {
    format!("{:#}", anyhow::Error::from(error))
}

/// Entry point; returns the process exit code.
pub async fn run(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("serve") => report(serve().await),
        Some("worker") => report(worker().await),
        Some("migrate") => report(migrate().await),
        Some("openapi") => {
            println!("{}", openapi_json());
            0
        }
        Some("cache-tags") if args[2..] == ["--json"] => {
            println!("{}", serde_json::json!(kernel::CacheTag::all_patterns()));
            0
        }
        Some("error-codes") if args[2..] == ["--json"] => report(print_error_codes()),
        Some("check") => report(check().await.context("check failed")),
        Some("healthcheck") => healthcheck(),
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
    use std::io::Write as _;

    // `None` when `--manifest` stands without a value.
    let manifest = match args.iter().position(|a| a == "--manifest") {
        None => Some("seed-manifest.json"),
        Some(i) => args
            .get(i + 1)
            .map(String::as_str)
            .filter(|path| !path.starts_with("--")),
    };
    let (true, Some(manifest)) = (args.iter().any(|a| a == "--test-data"), manifest) else {
        eprintln!(
            "usage: vocuc seed --test-data [--stories N] [--chapters N] [--words N] [--seed N] [--force-append] [--manifest <path>|-]"
        );
        return 2;
    };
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
            eprintln!("seed failed: {}", chain(e));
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
        manifest_path: std::path::PathBuf::from(manifest),
    };
    match catalog::api::seed_test_data(&db, &opts).await {
        Ok(report) => {
            let summary = format!(
                "seeded {} stories, {} chapters",
                report.stories, report.chapters
            );
            if manifest != "-" {
                println!("{summary}");
                return 0;
            }
            // stdout holds the manifest and nothing else.
            eprintln!("{summary}");
            if let Err(e) = writeln!(std::io::stdout(), "{}", report.manifest_json()) {
                eprintln!("seed failed: the data is stored, but the manifest was not printed: {e}");
                return 1;
            }
            0
        }
        Err(e) if e.status == 403 || e.status == 409 || e.status == 422 => {
            eprintln!("seed refused: {e}");
            2
        }
        Err(e) => {
            // The chain names the manifest path or the database problem.
            eprintln!("seed failed: {}", chain(e));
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

/// `vocuc healthcheck` (M0-20): GET `/ready` on the `VOCUC_BIND` port
/// (default 8080), at most 3 s in total, exit 0 only for status 200.
fn healthcheck() -> i32 {
    use std::io::{Read as _, Write as _};

    let port: u16 = std::env::var("VOCUC_BIND")
        .ok()
        .and_then(|bind| bind.rsplit(':').next().and_then(|p| p.parse().ok()))
        .unwrap_or(8080);
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let remaining = || deadline.saturating_duration_since(std::time::Instant::now());
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = match std::net::TcpStream::connect_timeout(&addr, remaining()) {
        Ok(stream) => stream,
        Err(e) => {
            eprintln!("healthcheck: connect {addr}: {e}");
            return 1;
        }
    };
    let _ = stream.set_read_timeout(Some(remaining()));
    let _ = stream.set_write_timeout(Some(remaining()));
    if let Err(e) =
        stream.write_all(b"GET /ready HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
    {
        eprintln!("healthcheck: write: {e}");
        return 1;
    }
    let mut buf = [0u8; 1024];
    let mut filled = 0;
    while filled < buf.len() && !buf[..filled].windows(2).any(|w| w == b"\r\n") {
        let left = remaining();
        if left.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(left));
        match stream.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) => {
                eprintln!("healthcheck: read: {e}");
                return 1;
            }
        }
    }
    let status_line = String::from_utf8_lossy(&buf[..filled]);
    let status: Option<u16> = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok());
    if status == Some(200) {
        0
    } else {
        eprintln!(
            "healthcheck: status {}",
            status.map_or("none".to_owned(), |c| c.to_string())
        );
        1
    }
}
