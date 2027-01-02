//! CLI modes: serve, worker, migrate, openapi, cache-tags, error-codes, check,
//! healthcheck, seed, publish, add-story (BACKEND §9).

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use kernel::{AppError, SystemClock};
use platform::jobs::{WorkerOptions, builtin_schedules, run_scheduler, run_worker_with_registry};
use platform::{AppState, BackgroundTasks, Config, Db, Ports, Registry};
use tokio_util::sync::CancellationToken;

use crate::modules::modules;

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
    for module in modules() {
        doc.merge((module.openapi)());
    }
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_owned())
}

/// Every error code a module declares, sorted, for the frontend contract check (INTEGRATION §8.2).
fn print_error_codes() -> anyhow::Result<()> {
    let mut codes = Registry::build(&modules())?.error_codes();
    codes.sort_unstable();
    println!("{}", serde_json::json!(codes));
    Ok(())
}

async fn state_from_config(config: Config) -> anyhow::Result<AppState> {
    let db = Db::connect(&config).await?;
    let registry = Registry::build(&modules()).map_err(anyhow::Error::from)?;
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
    let modules = modules();
    let background = BackgroundTasks::start(&modules, &state);
    let closing = CancellationToken::new();
    // `serve` counts the requests and stores them for the error check (OP-02).
    let counts = Arc::new(crate::alerts::RequestCounts::new(Arc::clone(&state.clock)));
    let counts_stop = CancellationToken::new();
    let counts_task = tokio::spawn(Arc::clone(&counts).run(state.db.clone(), counts_stop.clone()));
    let app = counts.count(crate::http::build_closable_router(
        state,
        &modules,
        extra,
        closing.clone(),
    ));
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
    // The rest of the counted requests is stored at the end.
    counts_stop.cancel();
    let _ = counts_task.await;
    Ok(())
}

async fn worker() -> anyhow::Result<()> {
    let config = Config::from_env()?;
    platform::init_telemetry(&config.log_level);
    if config.heartbeat_url.is_none() {
        tracing::warn!("VOCUC_HEARTBEAT_URL is not set; no signal is sent");
    }
    if config.state_dir.is_none() {
        tracing::warn!("VOCUC_STATE_DIR is not set; backup and certificate are not watched");
    }
    let heartbeat_url = config.heartbeat_url.clone();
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
    // The worker, which alone has the settings of Telegram, runs the alert
    // checks as a task of its own: no job, a stuck queue could not report
    // itself (OP-02).
    let alerts = crate::alerts::Alerts::new(
        state.db.clone(),
        Arc::clone(&state.ports.alerter),
        Arc::clone(&state.clock),
        crate::alerts::Sources::from_config(&state.config),
    );
    let alerts_task = tokio::spawn(alerts.run(crate::alerts::EVERY, token.clone()));
    let heartbeat_task = heartbeat_url.map(|url| {
        tokio::spawn(crate::heartbeat::run(
            state.db.clone(),
            url,
            crate::heartbeat::EVERY,
            token.clone(),
        ))
    });
    run_worker_with_registry(
        state.db.clone(),
        Arc::clone(&state.ports),
        Arc::clone(&state.registry),
        WorkerOptions::default(),
        token,
    )
    .await;
    let _ = scheduler_task.await;
    let _ = alerts_task.await;
    if let Some(task) = heartbeat_task {
        let _ = task.await;
    }
    Ok(())
}

/// Settings Release 1 needs before it can open (PL-01): mail, captcha key,
/// cookie key, 2FA key, media folder. Each missing one is named, never a value.
fn missing_release_settings(config: &Config) -> Vec<&'static str> {
    let mut missing = Vec::new();
    if config.smtp_url.is_none() {
        missing.push("VOCUC_SMTP_URL");
    }
    if config.mail_from.is_none() {
        missing.push("VOCUC_MAIL_FROM");
    }
    if config.turnstile_secret.is_none() {
        missing.push("VOCUC_TURNSTILE_SECRET");
    }
    if config.cookie_key.is_none() {
        missing.push("VOCUC_COOKIE_KEY");
    }
    if config.mfa_key.is_none() {
        missing.push("VOCUC_MFA_KEY");
    }
    if config.media_dir.is_none() {
        missing.push("VOCUC_MEDIA_DIR");
    }
    missing
}

async fn check(release: bool) -> anyhow::Result<()> {
    let config = Config::from_env()?;
    if release {
        let missing = missing_release_settings(&config);
        anyhow::ensure!(
            missing.is_empty(),
            "{}",
            missing
                .iter()
                .map(|name| format!("{name}: is required for Release 1"))
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
    let db = Db::connect(&config).await?;
    db.ping().await.context("database unreachable")?;
    let mut conn = db.acquire().await?;
    let applied: Vec<i64> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(&mut *conn)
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
        Some("serve") => {
            let code = report(serve().await);
            let _ = platform::telemetry::flush_logs(Duration::from_secs(5));
            code
        }
        Some("worker") => {
            let code = report(worker().await);
            let _ = platform::telemetry::flush_logs(Duration::from_secs(5));
            code
        }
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
        Some("check") if args[2..].is_empty() || args[2..] == ["--release"] => report(
            check(args[2..] == ["--release"])
                .await
                .context("check failed"),
        ),
        Some("admin") => admin(&args[2..]).await,
        Some("healthcheck") => healthcheck(),
        Some("seed") => seed(&args[2..]).await,
        Some("publish") => report(publish(&args[2..]).await),
        Some("add-story") => report(add_story(&args[2..]).await),
        _ => {
            eprintln!(
                "usage: vocuc <serve|worker|migrate|openapi|cache-tags --json|error-codes --json|check [--release]|healthcheck|seed --test-data|publish --story <slug> --title <title> --file <path|->|add-story --title <title> --author <pen name> --chapter-title <title> --file <path|-> [--slug <slug>] [--synopsis <text>]|admin bootstrap --email <email>|admin reset-2fa --email <email>>"
            );
            2
        }
    }
}

fn usage() -> i32 {
    eprintln!(
        "usage: vocuc <serve|worker|migrate|openapi|cache-tags --json|error-codes --json|check [--release]|healthcheck|seed --test-data|publish --story <slug> --title <title> --file <path|->|add-story --title <title> --author <pen name> --chapter-title <title> --file <path|-> [--slug <slug>] [--synopsis <text>]|admin bootstrap --email <email>|admin reset-2fa --email <email>>"
    );
    2
}

/// `vocuc admin bootstrap|reset-2fa --email <email>` (ID-01). The password
/// is read from the terminal, never from an argument.
async fn admin(args: &[String]) -> i32 {
    let (command, email) = match args {
        [command, flag, email] if flag == "--email" => (command.as_str(), email.as_str()),
        _ => return usage(),
    };
    match command {
        "bootstrap" => bootstrap(email).await,
        "reset-2fa" => {
            let done = async {
                let state = state_from_config(Config::from_env()?).await?;
                identity::api::reset_2fa(&state, email)
                    .await
                    .map_err(explain)
            }
            .await;
            report(done)
        }
        _ => usage(),
    }
}

/// The terminal with its echo off, restored when dropped.
struct NoEcho {
    saved: rustix::termios::Termios,
}

impl NoEcho {
    fn new() -> anyhow::Result<Self> {
        use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};
        let stdin = std::io::stdin();
        let saved = tcgetattr(&stdin).map_err(|e| anyhow::anyhow!("no terminal: {e}"))?;
        let mut quiet = saved.clone();
        quiet.local_modes.remove(LocalModes::ECHO);
        tcsetattr(&stdin, OptionalActions::Now, &quiet)
            .map_err(|e| anyhow::anyhow!("cannot turn the echo off: {e}"))?;
        Ok(Self { saved })
    }
}

impl Drop for NoEcho {
    fn drop(&mut self) {
        let _ = rustix::termios::tcsetattr(
            std::io::stdin(),
            rustix::termios::OptionalActions::Now,
            &self.saved,
        );
    }
}

fn ask(question: &str, input: &mut impl std::io::BufRead) -> anyhow::Result<String> {
    use std::io::Write as _;
    print!("{question}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    println!();
    Ok(line.trim_end_matches(['\n', '\r']).to_owned())
}

async fn bootstrap(email: &str) -> i32 {
    use std::io::IsTerminal as _;
    if !std::io::stdin().is_terminal() {
        eprintln!("admin bootstrap needs a terminal to read the password");
        return 1;
    }
    let passwords = (|| -> anyhow::Result<(String, String)> {
        let _quiet = NoEcho::new()?;
        let mut input = std::io::BufReader::new(std::io::stdin());
        let first = ask("Password: ", &mut input)?;
        let second = ask("Password again: ", &mut input)?;
        Ok((first, second))
    })();
    let (first, second) = match passwords {
        Ok(passwords) => passwords,
        Err(error) => {
            eprintln!("{error:#}");
            return 1;
        }
    };
    if first != second {
        eprintln!("the two passwords are not the same");
        return 1;
    }
    let done = async {
        let state = state_from_config(Config::from_env()?).await?;
        identity::api::bootstrap_owner(&state, email, &first)
            .await
            .map_err(explain)
    }
    .await;
    report(done)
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

/// `--name value` pairs. Refuses an option that is unknown, repeated, without a value or missing.
fn options<'a>(
    args: &'a [String],
    required: &[&str],
    optional: &[&str],
) -> anyhow::Result<BTreeMap<&'a str, &'a str>> {
    let known = |arg: &str| required.contains(&arg) || optional.contains(&arg);
    let mut found = BTreeMap::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(name) = args.next() {
        anyhow::ensure!(known(name), "unknown option: {name}");
        // `--title --file x`: the title was forgotten, it is not "--file".
        let value = args
            .next()
            .filter(|value| !known(value))
            .with_context(|| format!("{name} needs a value"))?;
        anyhow::ensure!(
            found.insert(name, value).is_none(),
            "{name} may be given only once"
        );
    }
    for name in required {
        anyhow::ensure!(found.contains_key(name), "{name} is required");
    }
    Ok(found)
}

/// The largest text `--file` takes: 4 MiB.
const MAX_TEXT_BYTES: u64 = 4_194_304;

/// Reads to the end, but never more than one byte over the limit.
fn read_text(source: impl Read) -> anyhow::Result<String> {
    let mut bytes = Vec::new();
    source.take(MAX_TEXT_BYTES + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() as u64 <= MAX_TEXT_BYTES,
        "the text is larger than 4 MiB"
    );
    String::from_utf8(bytes).context("the text is not UTF-8")
}

/// The chapter in a text file, or on standard input when `file` is `-`.
fn read_chapter(file: &str) -> anyhow::Result<kernel::BlockDocument> {
    let text = if file == "-" {
        read_text(std::io::stdin().lock()).context("cannot read standard input")
    } else {
        std::fs::File::open(file)
            .map_err(anyhow::Error::from)
            .and_then(read_text)
            .with_context(|| format!("cannot read {file}"))
    }?;
    let mut counter = 0_u64;
    Ok(kernel::BlockDocument::from_plain_text(&text, || {
        counter += 1;
        kernel::ParagraphId::new(format!("p{counter}"))
    }))
}

fn command_ctx(name: &str) -> kernel::Ctx {
    kernel::Ctx {
        actor: kernel::Actor::Guest { device: None },
        request_id: kernel::RequestId(name.to_owned()),
        now: kernel::Timestamp::now(),
    }
}

/// For the person at the keyboard: the error with the fields it names, or with its causes.
fn explain(error: AppError) -> anyhow::Error {
    let Some(fields) = &error.fields else {
        return error.into();
    };
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, rule)| format!("{name}: {rule}"))
        .collect();
    anyhow::anyhow!("{error}: {}", fields.join("; "))
}

async fn publish(args: &[String]) -> anyhow::Result<()> {
    let options = options(args, &["--story", "--title", "--file"], &[])?;
    let title = options["--title"].to_owned();
    let content = read_chapter(options["--file"])?;
    let state = state_from_config(Config::from_env()?).await?;
    let mut conn = state.db.acquire().await?;
    let story = catalog::api::public_story_by_slug(&mut conn, options["--story"])
        .await?
        .context("catalog.story_not_found")?;
    drop(conn);
    let ctx = command_ctx("cli-publish");
    let registry = Arc::clone(&state.registry);
    let (chapter, event_id) = platform::with_tx(&state.db, |conn| {
        Box::pin(async move {
            catalog::api::publish_new_chapter_with_event(
                conn, &ctx, &registry, story.id, &title, content,
            )
            .await
        })
    })
    .await
    .map_err(explain)?;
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

async fn add_story(args: &[String]) -> anyhow::Result<()> {
    let options = options(
        args,
        &["--title", "--author", "--chapter-title", "--file"],
        &["--slug", "--synopsis"],
    )?;
    let story = catalog::api::NewStory {
        slug: options.get("--slug").map(|&slug| slug.to_owned()),
        title: options["--title"].to_owned(),
        pen_name: options["--author"].to_owned(),
        synopsis: options.get("--synopsis").copied().unwrap_or("").to_owned(),
    };
    let chapter_title = options["--chapter-title"].to_owned();
    let content = read_chapter(options["--file"])?;
    let state = state_from_config(Config::from_env()?).await?;
    let ctx = command_ctx("cli-add-story");
    let registry = Arc::clone(&state.registry);
    let added = platform::with_tx(&state.db, |conn| {
        Box::pin(async move {
            catalog::api::add_story(conn, &ctx, &registry, story, &chapter_title, content).await
        })
    })
    .await
    .map_err(explain)?;
    println!(
        "{}",
        serde_json::json!({
            "storyId": added.story.id.to_string(),
            "slug": added.story.slug,
            "chapterId": added.chapter.id.to_string(),
            "number": added.chapter.number,
            "eventId": added.event_id.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<BTreeMap<String, String>, String> {
        let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
        options(&args, &["--title", "--file"], &["--slug"])
            .map(|found| {
                found
                    .into_iter()
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .collect()
            })
            .map_err(|e| e.to_string())
    }

    #[test]
    fn options_are_pairs_in_any_order() {
        let found = parse("--file - --title --Kiều-- --slug kieu").expect("all options are right");
        assert_eq!(found["--file"], "-");
        // A value may look like an option, as long as it is none of this command.
        assert_eq!(found["--title"], "--Kiều--");
        assert_eq!(found["--slug"], "kieu");
        let found = parse("--title a --file b").expect("the slug is optional");
        assert!(!found.contains_key("--slug"));
    }

    #[test]
    fn wrong_options_are_named() {
        for (line, message) in [
            ("--title a", "--file is required"),
            ("--file a", "--title is required"),
            ("--title a --file", "--file needs a value"),
            ("--title --file b", "--title needs a value"),
            ("--title a --slug --file b", "--slug needs a value"),
            (
                "--title a --file b --title c",
                "--title may be given only once",
            ),
            ("--title a --file b --sulg c", "unknown option: --sulg"),
            ("kieu --title a --file b", "unknown option: kieu"),
        ] {
            assert_eq!(parse(line), Err(message.to_owned()), "{line}");
        }
    }

    #[test]
    fn text_of_four_mebibytes_is_the_limit() {
        let limit = 4 * 1024 * 1024;
        let most = read_text(&vec![b'a'; limit][..]).expect("4 MiB are allowed");
        assert_eq!(most.len(), limit);

        let mut more = std::io::Cursor::new(vec![b'a'; limit + 100]);
        let refused = read_text(&mut more).expect_err("one byte more is too much");
        assert_eq!(refused.to_string(), "the text is larger than 4 MiB");
        assert_eq!(more.position(), limit as u64 + 1, "the rest is not read");
    }

    #[test]
    fn release_check_names_every_missing_setting() {
        use std::collections::HashMap;
        let config = |extra: &[(&str, &str)]| {
            let mut map: HashMap<String, String> = extra
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            map.insert(
                "VOCUC_DATABASE_URL".to_owned(),
                "postgres://app:pw@127.0.0.1:5432/vocuc".to_owned(),
            );
            map.insert(
                "VOCUC_PUBLIC_ORIGIN".to_owned(),
                "https://example.com".to_owned(),
            );
            Config::from_map(&map).unwrap()
        };
        assert_eq!(
            missing_release_settings(&config(&[])),
            [
                "VOCUC_SMTP_URL",
                "VOCUC_MAIL_FROM",
                "VOCUC_TURNSTILE_SECRET",
                "VOCUC_COOKIE_KEY",
                "VOCUC_MFA_KEY",
                "VOCUC_MEDIA_DIR",
            ]
        );
        let key = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
        let full = config(&[
            ("VOCUC_SMTP_URL", "smtps://mail.example:465"),
            ("VOCUC_MAIL_FROM", "from@mail.example"),
            ("VOCUC_TURNSTILE_SECRET", "secret"),
            ("VOCUC_COOKIE_KEY", key),
            ("VOCUC_MFA_KEY", key),
            ("VOCUC_MEDIA_DIR", "/var/lib/vocuc/media"),
        ]);
        assert_eq!(missing_release_settings(&full), Vec::<&str>::new());
        let partial = config(&[("VOCUC_MEDIA_DIR", "/var/lib/vocuc/media")]);
        assert_eq!(missing_release_settings(&partial).len(), 5);
        assert!(!missing_release_settings(&partial).contains(&"VOCUC_MEDIA_DIR"));
    }

    #[test]
    fn text_must_be_utf8() {
        assert_eq!(read_text("Kiều\n".as_bytes()).expect("UTF-8"), "Kiều\n");
        let refused = read_text(&b"Ki\xe1u"[..]).expect_err("not UTF-8");
        assert_eq!(refused.to_string(), "the text is not UTF-8");
    }
}
