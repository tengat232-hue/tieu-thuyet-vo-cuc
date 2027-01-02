//! `POST /reads` (M0-31): a browser reports a read with `navigator.sendBeacon`.
//!
//! Anyone can call this, so every part of the request is untrusted. Nothing here logs:
//! the address, the cookie and the device key identify a reader.

use std::collections::BTreeMap;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::rejection::BytesRejection;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kernel::{Actor, AppError, ChapterId, DeviceKey, RequestId};
use platform::AppState;
use platform::http::{ClientIp, error_response};
use rand::RngCore as _;
use rand::rngs::OsRng;
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::api::{ReadBeacon, viewer_key};

pub const BODY_LIMIT: usize = 1024;
const MAX_MS: u32 = 86_400_000;
const MAX_SCROLL_PCT: u8 = 100;
const DEVICE_COOKIE: &str = "vc_dev";

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadRequest {
    pub chapter_id: Uuid,
    /// Time on the chapter in milliseconds.
    #[schema(maximum = 86_400_000)]
    pub ms: u32,
    /// How far the reader scrolled, in percent.
    #[schema(maximum = 100)]
    pub scroll_pct: u8,
}

/// Browsers always send `Origin` with a beacon; other clients may leave it out.
pub(crate) fn origin_allowed(headers: &HeaderMap, public_origin: &str) -> bool {
    let own = public_origin.trim_end_matches('/').as_bytes();
    headers
        .get_all(header::ORIGIN)
        .iter()
        .all(|origin| origin.as_bytes() == own)
}

/// `sendBeacon` sends text as `text/plain;charset=UTF-8`.
fn is_json_or_text(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim)
        .is_some_and(|media_type| {
            media_type.eq_ignore_ascii_case("application/json")
                || media_type.eq_ignore_ascii_case("text/plain")
        })
}

fn parse_beacon(headers: &HeaderMap, body: &[u8]) -> Option<ReadRequest> {
    if !is_json_or_text(headers) {
        return None;
    }
    serde_json::from_slice::<ReadRequest>(body)
        .ok()
        .filter(|read| read.ms <= MAX_MS && read.scroll_pct <= MAX_SCROLL_PCT)
}

/// The device of the first valid `vc_dev` cookie.
pub(crate) fn device_from(headers: &HeaderMap) -> Option<DeviceKey> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == DEVICE_COOKIE)
        .find_map(|(_, value)| {
            let bytes = URL_SAFE_NO_PAD.decode(value).ok()?;
            bytes.try_into().ok().map(DeviceKey)
        })
}

pub(crate) fn new_device() -> DeviceKey {
    let mut bytes = [0; 16];
    OsRng.fill_bytes(&mut bytes);
    DeviceKey(bytes)
}

fn device_cookie(device: DeviceKey) -> HeaderValue {
    let value = URL_SAFE_NO_PAD.encode(device.0);
    HeaderValue::from_str(&format!(
        "{DEVICE_COOKIE}={value}; HttpOnly; Secure; SameSite=Lax; Path=/api/v1/reads; Max-Age=34560000"
    ))
    .expect("base64url is a valid header value")
}

#[utoipa::path(
    post,
    path = "/api/v1/reads",
    request_body(content(
        (ReadRequest = "application/json"),
        (ReadRequest = "text/plain")
    )),
    responses(
        (status = 204, description = "Taken; never tells whether the read counts"),
        (status = 403, description = "The Origin header names another site"),
        (status = 413, description = "Body over 1 KB"),
        (status = 422, description = "Malformed beacon")
    )
)]
pub async fn post_read(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Extension(ClientIp(ip)): Extension<ClientIp>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    if !origin_allowed(&headers, state.config.public_origin.as_str()) {
        return error_response(&AppError::forbidden("stats.bad_origin"), &request_id);
    }
    let body = match body {
        Ok(body) => body,
        Err(rejection) => return rejection.into_response(),
    };
    let Some(read) = parse_beacon(&headers, &body) else {
        let fields = BTreeMap::from([(
            "body".to_owned(),
            "must be JSON {chapterId: uuid, ms: 0..=86400000, scrollPct: 0..=100}",
        )]);
        return error_response(&AppError::invalid("stats.bad_beacon", fields), &request_id);
    };

    let known = device_from(&headers);
    let device = known.unwrap_or_else(new_device);
    let guest = Actor::Guest {
        device: Some(device),
    };
    crate::runtime::record(ReadBeacon {
        chapter_id: ChapterId::from_uuid(read.chapter_id),
        viewer: viewer_key(&guest, ip),
        at: state.clock.now(),
    });
    let mut response = StatusCode::NO_CONTENT.into_response();
    if known.is_none() {
        response
            .headers_mut()
            .insert(header::SET_COOKIE, device_cookie(device));
    }
    response
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(post_read), components(schemas(ReadRequest)))]
struct ReadApi;

#[must_use]
pub fn openapi() -> utoipa::openapi::OpenApi {
    <ReadApi as utoipa::OpenApi>::openapi()
}
