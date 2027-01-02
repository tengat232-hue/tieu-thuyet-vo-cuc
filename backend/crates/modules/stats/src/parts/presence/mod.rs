//! `presence` part: readers online, in the memory of the API process, and the samples of the
//! number for the 24-hour chart (ST-02, ALGORITHMS-R1 section 18).

mod counter;

use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Extension, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kernel::{Actor, AppError, DeviceKey, Timestamp};
use platform::http::ClientIp;
use platform::{AppState, BackgroundDef, Db, ModuleDef};
use tokio_util::sync::CancellationToken;

pub use self::counter::{MAX_READERS, Presence};
use crate::api::dto::PresenceRequest;
use crate::api::{SampleKey, ViewerKey, db_err, viewer_key};
use crate::http::reads::{device_from, new_device, origin_allowed};

/// Right after a start most readers have not given a sign yet.
const WARM_UP: time::Duration = time::Duration::seconds(60);
const SAMPLE_SECS: i64 = 300;
const KEPT: time::Duration = time::Duration::days(30);

static PRESENCE: LazyLock<Presence> = LazyLock::new(Presence::new);

/// A reader is here: memory only.
pub fn sign_of_life(viewer: ViewerKey, at: Timestamp) {
    PRESENCE.sign(viewer, at);
}

/// Readers online now, in this process.
#[must_use]
pub fn readers_online() -> u32 {
    PRESENCE.online(Timestamp::now())
}

/// `{}` and nothing else. The derived `PresenceRequest` would take `[]` as well.
fn is_empty_object(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(body)
        .is_ok_and(|fields| fields.is_empty())
}

fn device_cookie(device: DeviceKey) -> HeaderValue {
    let value = URL_SAFE_NO_PAD.encode(device.0);
    HeaderValue::from_str(&format!(
        "vc_dev={value}; HttpOnly; Secure; SameSite=Lax; Path=/api/v1/presence; Max-Age=34560000"
    ))
    .expect("base64url is a valid header value")
}

#[utoipa::path(
    post,
    path = "/api/v1/presence",
    request_body = PresenceRequest,
    responses((status = 204, description = "Taken"))
)]
pub async fn presence(
    State(state): State<AppState>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    extensions: Extensions,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    let counts = body.is_ok_and(|body| is_empty_object(&body))
        && origin_allowed(&headers, state.config.public_origin.as_str());
    if !counts {
        return response;
    }
    let reader = match extensions.get::<Actor>() {
        Some(actor @ Actor::User { .. }) => actor.clone(),
        _ => {
            let device = device_from(&headers).unwrap_or_else(|| {
                let device = new_device();
                let cookie = device_cookie(device);
                response.headers_mut().insert(header::SET_COOKIE, cookie);
                device
            });
            Actor::Guest {
                device: Some(device),
            }
        }
    };
    sign_of_life(viewer_key(&reader, ip), state.clock.now());
    response
}

/// Stores the number of the running 5-minute step and forgets old ones. Nothing in the first
/// minute after `started`: a gap is honest, a low number is not.
///
/// # Errors
/// A database error.
pub async fn sample_once(
    db: &Db,
    presence: &Presence,
    started: Timestamp,
    now: Timestamp,
) -> Result<bool, AppError> {
    let now_at = now.as_offset();
    if now_at - started.as_offset() < WARM_UP {
        return Ok(false);
    }
    let second = now_at.unix_timestamp();
    let step = time::OffsetDateTime::from_unix_timestamp(second - second.rem_euclid(SAMPLE_SECS))
        .map_err(|e| AppError::internal(anyhow::Error::from(e)))?;
    let mut conn = db.acquire().await?;
    sqlx::query(
        "insert into stats.metrics_samples as kept (key, at, value) values ($1, $2, $3) \
         on conflict (key, at) do update set value = greatest(kept.value, excluded.value)",
    )
    .bind(SampleKey::ReadersOnline.stored())
    .bind(step)
    .bind(f64::from(presence.online(now)))
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    sqlx::query("delete from stats.metrics_samples where at < $1")
        .bind(now_at - KEPT)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(true)
}

/// The background task `stats.presence_sample`. It runs beside the counter: a job would run in
/// the worker, which never sees a reader.
fn run(state: AppState, token: CancellationToken) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        tokio::select! {
            () = token.cancelled() => {}
            () = sample_for_ever(&state) => {}
        }
    })
}

async fn sample_for_ever(state: &AppState) {
    let started = state.clock.now();
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let now = state.clock.now();
        if let Err(error) = sample_once(&state.db, &PRESENCE, started, now).await {
            let cause = format!("{:#}", anyhow::Error::from(error));
            tracing::error!(%cause, "the readers online were not stored");
        }
    }
}

const BACKGROUND: &[BackgroundDef] = &[BackgroundDef {
    name: "stats.presence_sample",
    run,
}];

#[derive(utoipa::OpenApi)]
#[openapi(paths(presence), components(schemas(PresenceRequest)))]
struct Api;

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router.route("/presence", post(presence))
}

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <Api as utoipa::OpenApi>::openapi()
}

#[must_use]
pub const fn def() -> ModuleDef {
    ModuleDef {
        name: "stats",
        routes,
        openapi,
        jobs: &[],
        subscriptions: &[],
        schedules: &[],
        error_codes: &[],
        background: BACKGROUND,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::testing::PartTest;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn routes_are_documented() {
        let t = PartTest::new(routes, openapi).await;
        t.documented("POST", "/api/v1/presence");
    }
}
