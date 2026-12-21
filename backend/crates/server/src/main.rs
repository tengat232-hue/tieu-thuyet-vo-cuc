//! `vocuc` binary entrypoint (M0-06 verify stub, DO NOT MERGE).

use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use axum::Router;
use kernel::SystemClock;
use platform::jobs::{WorkerOptions, run_scheduler, run_worker};
use platform::{AppState, Config, Db, Ports, Registry, init_telemetry, migrate};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use utoipa::openapi::{Info, OpenApi, Paths};

fn build_openapi() -> OpenApi {
    let mut doc = OpenApi::new(
        Info::new("Tiểu Thuyết Vô Cực API", env!("CARGO_PKG_VERSION")),
        Paths::new(),
    );
    doc.openapi = utoipa::openapi::OpenApiVersion::OpenApi31;
    doc
}

#[cfg(debug_assertions)]
fn debug_test_routes() -> Router<AppState> {
    use axum::Json;
    use axum::extract::Query;
    use axum::routing::get;
    use serde_json::json;
    use std::collections::HashMap;
    use std::time::Duration;

    if std::env::var("VOCUC_ENABLE_TEST_ROUTES").as_deref() != Ok("1") {
        return Router::new();
    }
    Router::new().route(
        "/__test/slow",
        get(|Query(q): Query<HashMap<String, String>>| async move {
            let ms = q
                .get("ms")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(500)
                .min(5000);
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Json(json!({ "status": "ok" }))
        }),
    )
}

#[cfg(not(debug_assertions))]
fn debug_test_routes() -> Router<AppState> {
    Router::new()
}

async fn shutdown_signal() {
    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler");
    tokio::select! {
        _ = sigterm.recv() => {},
        _ = tokio::signal::ctrl_c() => {},
    }
}

async fn cmd_serve() -> ExitCode {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    init_telemetry(&cfg.log_level);
    let Ok(db) = Db::connect(&cfg).await else {
        eprintln!("failed to connect to database");
        return ExitCode::FAILURE;
    };
    let mods = server::modules::all();
    let registry = match Registry::build(&mods) {
        Ok(r) => Arc::new(r),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let bind = cfg.bind;
    let state = AppState {
        db,
        ports: Arc::new(Ports::default()),
        config: Arc::new(cfg),
        clock: Arc::new(SystemClock),
        registry,
    };
    let app = server::http::build_router(state, &mods, debug_test_routes());
    let Ok(listener) = TcpListener::bind(bind).await else {
        eprintln!("failed to bind {bind}");
        return ExitCode::FAILURE;
    };
    let res = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;
    if res.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

async fn cmd_worker() -> ExitCode {
    let Ok(cfg) = Config::from_env() else {
        return ExitCode::FAILURE;
    };
    init_telemetry(&cfg.log_level);
    let Ok(db) = Db::connect(&cfg).await else {
        return ExitCode::FAILURE;
    };
    let mods = server::modules::all();
    let Ok(registry) = Registry::build(&mods) else {
        return ExitCode::FAILURE;
    };
    let shutdown = CancellationToken::new();
    let s1 = shutdown.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        s1.cancel();
    });
    let w = run_worker(
        db.clone(),
        registry.job_handlers(),
        WorkerOptions::default(),
        shutdown.clone(),
    );
    let s = run_scheduler(db, registry.schedules(), Arc::new(SystemClock), shutdown);
    tokio::join!(w, s);
    ExitCode::SUCCESS
}

async fn cmd_migrate() -> ExitCode {
    let Ok(url) = std::env::var("VOCUC_DATABASE_MIGRATOR_URL") else {
        eprintln!("VOCUC_DATABASE_MIGRATOR_URL is required");
        return ExitCode::FAILURE;
    };
    match migrate(&url).await {
        Ok(report) => {
            println!("applied migrations: {:?}", report.applied);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("migrate failed: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn cmd_check() -> ExitCode {
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(db) = Db::connect(&cfg).await else {
        eprintln!("database unreachable");
        return ExitCode::FAILURE;
    };
    if db.ping().await.is_err() {
        eprintln!("database ping failed");
        return ExitCode::FAILURE;
    }
    match server::health::migrations_pending(&db).await {
        Ok(false) => {
            println!("ok");
            ExitCode::SUCCESS
        }
        Ok(true) => {
            eprintln!("pending migrations");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("migration check failed: {e}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "serve".to_owned());
    match cmd.as_str() {
        "serve" => cmd_serve().await,
        "worker" => cmd_worker().await,
        "migrate" => cmd_migrate().await,
        "openapi" => {
            match serde_json::to_string_pretty(&build_openapi()) {
                Ok(s) => {
                    println!("{s}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        "check" => cmd_check().await,
        other => {
            eprintln!("unknown command: {other}");
            ExitCode::FAILURE
        }
    }
}
