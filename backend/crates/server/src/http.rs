//! Router assembly and middleware stack (BACKEND section 3).

use std::any::Any;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::body::{Body, HttpBody as _};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures::{FutureExt as _, StreamExt as _, TryFutureExt as _};
use kernel::{Actor, AppError, Clock, RequestId};
use platform::access::csrf_layer;
use platform::http::{API_PREFIX, DirectCall, api_route, request_id};
use platform::rate_limit::{Decision, RateClass, RateKey, RateLimitStore, RateTable, rate_class};
use platform::{AppState, ModuleDef};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{NotForContentType, Predicate as _, SizeAbove};

use crate::error::{envelope, error_response};

/// Moved to `platform` so modules can read it (M0-31 contract); re-exported here so the
/// `server::http::ClientIp` path stays valid.
pub use platform::http::ClientIp;

/// Every answer to a logged-in request, and every answer of the server itself that takes the
/// place of the one of a route.
const NOT_STORED: HeaderValue = HeaderValue::from_static("private, no-store");

/// How large a request may be, how long it may take, and how many of its kind may be in
/// memory at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyClass {
    Beacon,
    Default,
    Draft,
    Cover,
    Import,
}

/// Method, route without `/api/v1`, class. Every other route is `Default`: nobody raises the
/// default to make one route work. At worst 16 x 0.5 + 4 x 5 + 20 = 48 MB are in memory.
pub const BODY_CLASSES: &[(&str, &str, BodyClass)] = &[
    ("POST", "/reads", BodyClass::Beacon),
    ("POST", "/presence", BodyClass::Beacon),
    ("PATCH", "/studio/chapters/{id}", BodyClass::Draft),
    ("POST", "/studio/stories/{id}/chapters", BodyClass::Draft),
    ("POST", "/media", BodyClass::Cover),
    ("POST", "/studio/stories/{id}/import", BodyClass::Import),
];

impl BodyClass {
    fn of(request: &Request) -> Self {
        let method = request.method().as_str();
        let route = api_route(request.extensions());
        BODY_CLASSES
            .iter()
            .find(|(m, r, _)| *m == method && Some(*r) == route)
            .map_or(Self::Default, |(_, _, class)| *class)
    }

    const fn bytes(self) -> u64 {
        match self {
            Self::Beacon => 1_024,
            Self::Default => 65_536,
            Self::Draft => 524_288,
            Self::Cover => 5_242_880,
            Self::Import => 20_971_520,
        }
    }

    /// For the whole request, from its headers to the answer.
    const fn time(self) -> Duration {
        match self {
            Self::Beacon | Self::Default | Self::Draft => Duration::from_secs(10),
            Self::Cover => Duration::from_secs(30),
            Self::Import => Duration::from_mins(1),
        }
    }
}

/// The places for large requests. Both routes for drafts share theirs.
struct Places {
    draft: Arc<Semaphore>,
    cover: Arc<Semaphore>,
    import: Arc<Semaphore>,
}

impl Places {
    fn new() -> Self {
        Self {
            draft: Arc::new(Semaphore::new(16)),
            cover: Arc::new(Semaphore::new(4)),
            import: Arc::new(Semaphore::new(1)),
        }
    }

    fn of(&self, class: BodyClass) -> Option<Arc<Semaphore>> {
        match class {
            BodyClass::Beacon | BodyClass::Default => None,
            BodyClass::Draft => Some(Arc::clone(&self.draft)),
            BodyClass::Cover => Some(Arc::clone(&self.cover)),
            BodyClass::Import => Some(Arc::clone(&self.import)),
        }
    }
}

fn valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

async fn health() -> Response {
    Json(serde_json::json!({ "status": "ok" })).into_response()
}

/// What `/ready` last said, for one router: the reason is logged when the
/// state changes, not on every probe (OP-02).
#[derive(Default)]
struct ReadyLog(Mutex<Option<bool>>);

async fn ready(
    State(state): State<AppState>,
    axum::Extension(request_id): axum::Extension<RequestId>,
    axum::Extension(log): axum::Extension<Arc<ReadyLog>>,
) -> Response {
    match ready_check(&state).await {
        Ok(()) => {
            log.changed(true, "");
            Json(serde_json::json!({ "status": "ok" })).into_response()
        }
        Err(reason) => {
            log.changed(false, &reason);
            envelope(503, "server.not_ready", &request_id)
        }
    }
}

impl ReadyLog {
    fn changed(&self, ready: bool, reason: &str) {
        let mut last = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last == Some(ready) {
            return;
        }
        let was = last.replace(ready);
        drop(last);
        if ready {
            if was == Some(false) {
                tracing::info!("ready again");
            }
        } else {
            tracing::warn!(error = %reason, "not ready");
        }
    }
}

/// `Err` is the reason, for the log; it never reaches the answer.
async fn ready_check(state: &AppState) -> Result<(), String> {
    let mut conn = state
        .db
        .acquire()
        .await
        .map_err(|e| format!("{:#}", anyhow::Error::from(e)))?;
    // No pending migrations: every known version is applied.
    let applied: Vec<i64> =
        sqlx::query_scalar("select version from _sqlx_migrations order by version")
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| format!("{e}"))?;
    let missing: Vec<String> = crate::KNOWN_MIGRATIONS
        .iter()
        .filter(|v| !applied.contains(v))
        .map(i64::to_string)
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("migrations not applied: {}", missing.join(", ")))
    }
}

fn request_id_from(headers: &HeaderMap) -> RequestId {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|v| valid_request_id(v))
        .map_or_else(
            || RequestId(uuid::Uuid::now_v7().to_string()),
            |v| RequestId(v.to_owned()),
        )
}

async fn request_id_middleware(mut request: Request, next: Next) -> Response {
    let request_id = request_id_from(request.headers());
    request.extensions_mut().insert(request_id.clone());
    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(&request_id.0) {
        response.headers_mut().insert("x-request-id", value);
    }
    response
}

async fn tracing_middleware(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map_or("<unmatched>", axum::extract::MatchedPath::as_str)
        .to_owned();
    let has_cookie = request.headers().contains_key(header::COOKIE);
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map_or_else(String::new, |r| r.0.clone());
    let response = next.run(request).await;
    tracing::info!(
        request_id = %request_id,
        method = known_method(method.as_str()),
        route = %route,
        status = response.status().as_u16(),
        latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        has_cookie,
        "request"
    );
    response
}

/// Loopback, or an address that is not used on the internet. `100.64.0.0/10` is not one of
/// them: whole mobile networks share it.
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    }
}

/// The nine standard methods by name; every other one is `<other>`, so a
/// made-up method cannot fill the log (OP-02). Compared exactly.
fn known_method(method: &str) -> &str {
    match method {
        "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "CONNECT" | "OPTIONS" | "TRACE" | "PATCH" => {
            method
        }
        _ => "<other>",
    }
}

/// Finds the address of the reader, and marks a request that came not through nginx but
/// directly from this machine ([`DirectCall`]).
async fn client_ip_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    // `::ffff:a.b.c.d`, as a socket for both kinds of addresses sees IPv4, is a.b.c.d.
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical());
    let real = request
        .headers()
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<IpAddr>().ok());
    let nginx = state.config.trusted_proxy.map(|ip| ip.to_canonical());
    let ip = match peer {
        Some(peer) if nginx == Some(peer) => real.unwrap_or(peer),
        Some(peer) => {
            if is_private(peer) {
                request.extensions_mut().insert(DirectCall);
            }
            peer
        }
        None => IpAddr::V4(Ipv4Addr::LOCALHOST),
    };
    request.extensions_mut().insert(ClientIp(ip));
    next.run(request).await
}

/// Answers to a logged-in person stay with that person, whatever the route says.
async fn no_store_middleware(request: Request, next: Next) -> Response {
    let actor = request.extensions().get::<Actor>();
    let logged_in = actor.is_some_and(|actor| actor.user_id().is_some());
    let response = next.run(request).await;
    if logged_in {
        not_stored(response)
    } else {
        response
    }
}

fn not_stored(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, NOT_STORED);
    response
}

/// The counters of the rate limits and the clock they use.
#[derive(Clone)]
struct RateLimits {
    counters: Arc<RateTable>,
    clock: Arc<dyn Clock>,
}

async fn rate_limit_middleware(
    State(limits): State<RateLimits>,
    request: Request,
    next: Next,
) -> Response {
    let extensions = request.extensions();
    // Looking for paths that do not exist is reading.
    let class =
        api_route(extensions).map_or(RateClass::Read, |route| rate_class(request.method(), route));
    let quotas = class.quotas();
    let mut keys = Vec::with_capacity(2);
    // The web container renders pages for many readers from one address.
    if class != RateClass::Read || extensions.get::<DirectCall>().is_none() {
        let ip = extensions
            .get::<ClientIp>()
            .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |ip| ip.0);
        keys.push((RateKey::address(class, ip), quotas.address));
    }
    if let Some(user) = extensions.get::<Actor>().and_then(Actor::user_id) {
        keys.push((RateKey::account(class, user), quotas.account));
    }
    let Decision::Refused { retry_after_secs } = limits.counters.check(&keys, limits.clock.now())
    else {
        return next.run(request).await;
    };
    if class == RateClass::Beacon {
        // A script learns nothing.
        return StatusCode::NO_CONTENT.into_response();
    }
    let error = envelope(
        429,
        "request.rate_limited",
        &request_id(request.extensions()),
    );
    ([(header::RETRY_AFTER, retry_after_secs)], error).into_response()
}

#[derive(Debug, Clone, Copy)]
enum BodyRefusal {
    TooLarge,
    Busy,
}

impl BodyRefusal {
    fn answer(self, request_id: &RequestId) -> Response {
        match self {
            Self::TooLarge => envelope(413, "server.body_too_large", request_id),
            Self::Busy => {
                let error = envelope(503, "server.busy", request_id);
                ([(header::RETRY_AFTER, 5)], error).into_response()
            }
        }
    }
}

/// What the reader of a body leaves for the middleware. The middleware holds it until the
/// handler has ended, however it ends, and with it the place of the request.
#[derive(Default)]
struct Reading {
    refusal: OnceLock<BodyRefusal>,
    place: OnceLock<OwnedSemaphorePermit>,
}

impl Reading {
    /// Notes why the body cannot be read; the handler sees only that it broke off.
    fn refuse(&self, refusal: BodyRefusal) -> axum::Error {
        self.refusal.get_or_init(|| refusal);
        axum::Error::new(io::Error::other("the request body was refused"))
    }

    /// Runs when the handler begins to read, so after it has checked who is asking.
    fn begin(
        &self,
        announced: u64,
        limit: u64,
        places: Option<Arc<Semaphore>>,
    ) -> Result<(), axum::Error> {
        if announced > limit {
            return Err(self.refuse(BodyRefusal::TooLarge));
        }
        if let Some(places) = places {
            let place = places
                .try_acquire_owned()
                .map_err(|_| self.refuse(BodyRefusal::Busy))?;
            self.place.get_or_init(|| place);
        }
        Ok(())
    }
}

/// `body`, but it breaks off when it is longer than its class allows, or at once when all
/// places are taken.
fn limited(
    body: Body,
    class: BodyClass,
    places: Option<Arc<Semaphore>>,
    reading: Arc<Reading>,
) -> Body {
    let announced = body.size_hint().lower();
    let chunks = async move {
        reading.begin(announced, class.bytes(), places)?;
        let mut left = class.bytes();
        Ok::<_, axum::Error>(body.into_data_stream().map(move |chunk| {
            let chunk = chunk?;
            left = left
                .checked_sub(chunk.len() as u64)
                .ok_or_else(|| reading.refuse(BodyRefusal::TooLarge))?;
            Ok(chunk)
        }))
    };
    Body::from_stream(chunks.try_flatten_stream())
}

/// Size and number of requests. Nothing happens before the handler reads the body, so a
/// guest is refused as a guest, and takes no place.
async fn body_middleware(
    State(places): State<Arc<Places>>,
    request: Request,
    next: Next,
) -> Response {
    let request_id = request_id(request.extensions());
    let class = BodyClass::of(&request);
    let reading = Arc::new(Reading::default());
    let mut request =
        request.map(|body| limited(body, class, places.of(class), Arc::clone(&reading)));
    // Otherwise axum stops at 2 MB.
    DefaultBodyLimit::disable().apply(&mut request);
    let response = next.run(request).await;
    match reading.refusal.get() {
        Some(refusal) => refusal.answer(&request_id),
        None => response,
    }
}

/// Ends a request after the time of its class, or at once when the server closes after the
/// shutdown drain.
async fn timeout_middleware(
    State(closing): State<CancellationToken>,
    request: Request,
    next: Next,
) -> Response {
    let request_id = request_id(request.extensions());
    let time = BodyClass::of(&request).time();
    tokio::select! {
        biased;
        () = closing.cancelled() => {}
        response = next.run(request) => return response,
        () = tokio::time::sleep(time) => {}
    }
    not_stored(envelope(503, "server.timeout", &request_id))
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/json"))
}

/// Gives the envelope to the errors that axum and tower-http answer themselves.
async fn envelope_middleware(request: Request, next: Next) -> Response {
    let request_id = request_id(request.extensions());
    let response = next.run(request).await;
    let status = response.status();
    let failed = status.is_client_error() || status.is_server_error();
    if !failed || is_json(response.headers()) {
        return response;
    }
    let code = match status {
        StatusCode::METHOD_NOT_ALLOWED => "server.method_not_allowed",
        StatusCode::PAYLOAD_TOO_LARGE => "server.body_too_large",
        _ => "server.bad_request",
    };
    let (mut parts, _) = response.into_parts();
    // These describe the body that is replaced; the new content type overwrites the old.
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::CONTENT_ENCODING);
    let (json, body) = envelope(status.as_u16(), code, &request_id).into_parts();
    parts.headers.extend(json.headers);
    Response::from_parts(parts, body)
}

/// The text of a panic; `panic!` gives a `&str` or a `String`.
fn panic_text(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&'static str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

async fn panic_middleware(request: Request, next: Next) -> Response {
    let request_id = request_id(request.extensions());
    match std::panic::AssertUnwindSafe(next.run(request))
        .catch_unwind()
        .await
    {
        Ok(response) => response,
        Err(panic) => {
            let cause = anyhow::anyhow!("panic: {}", panic_text(&*panic));
            not_stored(error_response(&AppError::internal(cause), &request_id))
        }
    }
}

async fn not_found(request: Request) -> Response {
    let request_id = request_id(request.extensions());
    envelope(404, "server.not_found", &request_id)
}

pub fn build_router(state: AppState, modules: &[ModuleDef], extra: Router<AppState>) -> Router {
    build_closable_router(state, modules, extra, CancellationToken::new())
}

/// Like [`build_router`]; when `closing` is cancelled, open requests end with a 503 and
/// no new one starts, so no handler runs on after the background tasks have stopped.
pub fn build_closable_router(
    state: AppState,
    modules: &[ModuleDef],
    extra: Router<AppState>,
    closing: CancellationToken,
) -> Router {
    let limits = RateLimits {
        counters: Arc::new(RateTable::new()),
        clock: Arc::clone(&state.clock),
    };
    let body = middleware::from_fn_with_state(Arc::new(Places::new()), body_middleware);
    let mut api = Router::new();
    for module in modules {
        api = (module.routes)(api);
    }
    // Around everything below `/api/v1`, also paths that do not exist, and nothing else. The
    // last one is the outermost.
    let api = api
        .fallback(not_found)
        .layer(body.clone())
        .layer(middleware::from_fn_with_state(
            limits,
            rate_limit_middleware,
        ))
        .layer(csrf_layer(state.config.public_origin.as_str()))
        .layer(middleware::from_fn(no_store_middleware))
        .layer(middleware::from_fn(crate::session::layer));
    let outer = Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .merge(extra)
        .fallback(not_found)
        .layer(body)
        .nest(API_PREFIX, api);
    // The pictures below `/media/` stand outside `/api/v1` (MD-01).
    media::api::files(outer)
        .layer(middleware::from_fn_with_state(closing, timeout_middleware))
        .layer(middleware::from_fn(panic_middleware))
        .layer(middleware::from_fn(envelope_middleware))
        .layer(CompressionLayer::new().gzip(true).br(true).compress_when(
            // WebP is compressed already, and a strong ETag belongs
            // to exactly the stored bytes.
            SizeAbove::new(1024).and(NotForContentType::IMAGES),
        ))
        .layer(middleware::from_fn(tracing_middleware))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            client_ip_middleware,
        ))
        .layer(middleware::from_fn(request_id_middleware))
        .layer(axum::Extension(Arc::new(ReadyLog::default())))
        .with_state(state)
}
