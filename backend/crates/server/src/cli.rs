//! CLI modes: serve, worker, migrate, openapi, check (BACKEND §9).

use std::sync::Arc;
use std::time::Duration;

use kernel::SystemClock;
use platform::jobs::{WorkerOptions, builtin_schedules, run_scheduler, run_worker};
use platform::{AppState, Config, Db, Ports, Registry};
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
    let app = crate::http::build_router(state, MODULES, extra);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let token = shutdown_token();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move { token.cancelled().await })
    .await?;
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

async fn publish(args: &[String]) -> anyhow::Result<()> {
    let mut story_slug: Option<&str> = None;
    let mut title: Option<&str> = None;
    let mut file_path: Option<&str> = None;
    let mut idx = 2;
    while idx < args.len() {
        match args.get(idx).map(String::as_str) {
            Some("--story") => {
                story_slug = args.get(idx + 1).map(String::as_str);
                idx += 2;
            }
            Some("--title") => {
                title = args.get(idx + 1).map(String::as_str);
                idx += 2;
            }
            Some("--file") => {
                file_path = args.get(idx + 1).map(String::as_str);
                idx += 2;
            }
            Some(other) => anyhow::bail!("unknown argument: {other}"),
            None => break,
        }
    }
    let slug = story_slug.ok_or_else(|| anyhow::anyhow!("missing --story"))?;
    let title = title.ok_or_else(|| anyhow::anyhow!("missing --title"))?;
    let path = file_path.ok_or_else(|| anyhow::anyhow!("missing --file"))?;

    let config = Config::from_env()?;
    let state = state_from_config(config).await?;
    let text = std::fs::read_to_string(path)?;
    let mut n = 0_u32;
    let content = kernel::BlockDocument::from_plain_text(&text, || {
        n += 1;
        kernel::ParagraphId::new(format!("p{n}")).expect("valid paragraph id")
    });
    let mut conn = state.db.pool().acquire().await?;
    let story = catalog::api::public_story_by_slug(&mut conn, slug)
        .await?
        .ok_or_else(|| anyhow::anyhow!("story not visible: {slug}"))?;
    drop(conn);

    let now = kernel::Clock::now(state.clock.as_ref());
    let caps: kernel::CapabilitySet = kernel::Capability::ALL.iter().copied().collect();
    let ctx = kernel::Ctx {
        actor: kernel::Actor::User {
            id: story.author.user_id,
            roles: vec![kernel::RoleKey("system".to_owned())],
            capabilities: caps,
            verified: true,
            mfa_at: Some(now),
            is_owner: true,
        },
        request_id: kernel::RequestId(uuid::Uuid::now_v7().to_string()),
        now,
    };
    let title_owned = title.to_owned();
    let registry = Arc::clone(&state.registry);
    let chapter = platform::with_tx(&state.db, |tx| {
        let doc = content.clone();
        let c = ctx.clone();
        let t = title_owned.clone();
        let r = Arc::clone(&registry);
        Box::pin(async move {
            catalog::api::publish_new_chapter(tx, &c, r.as_ref(), story.id, &t, doc).await
        })
    })
    .await?;
    let event_id = uuid::Uuid::now_v7();
    let out = serde_json::json!({
        "chapterId": chapter.id.as_uuid(),
        "number": chapter.number.unwrap_or(0),
        "eventId": event_id,
    });
    println!("{out}");
    Ok(())
}

/// Entry point; returns the process exit code.
pub async fn run(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("serve") => report(serve().await),
        Some("worker") => report(worker().await),
        Some("publish") => report(publish(args).await),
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
        Some("check") => check().await,
        _ => {
            eprintln!("usage: vocuc <serve|worker|migrate|openapi|check>");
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
