//! `POST /reads` handler (M0-31 verify stub, DO NOT MERGE).

use std::net::{IpAddr, Ipv4Addr};

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kernel::{Actor, ChapterId, DeviceKey, RequestId};
use platform::AppState;
use platform::http::ClientIp;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use utoipa::openapi::path::{OperationBuilder, PathItemBuilder};
use utoipa::openapi::{HttpMethod, OpenApi, OpenApiBuilder, PathsBuilder, ResponseBuilder};
use uuid::Uuid;

use crate::api::{IngestOutcome, ReadBeacon, viewer_key};
use crate::runtime::{aggregator, notify_flush};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeaconBody {
    chapter_id: Uuid,
    ms: u64,
    scroll_pct: u8,
}

fn error_json(status: StatusCode, code: &'static str, request_id: &str) -> Response {
    (
        status,
        Json(json!({
            "error": {
                "code": code,
                "message": code,
                "requestId": request_id,
            }
        })),
    )
        .into_response()
}

fn parse_device_cookie(headers: &HeaderMap) -> Option<DeviceKey> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some(val) = part.trim().strip_prefix("vc_dev=") {
            let bytes = URL_SAFE_NO_PAD.decode(val).ok()?;
            let arr: [u8; 16] = bytes.try_into().ok()?;
            return Some(DeviceKey(arr));
        }
    }
    None
}

pub async fn post_read(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    client_ip: Option<Extension<ClientIp>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let expected = state.config.public_origin.as_str().trim_end_matches('/');
        if origin.to_str().ok() != Some(expected) {
            return error_json(StatusCode::FORBIDDEN, "stats.bad_origin", &request_id.0);
        }
    }
    let Ok(parsed) = serde_json::from_slice::<BeaconBody>(&body) else {
        return error_json(
            StatusCode::UNPROCESSABLE_ENTITY,
            "stats.bad_beacon",
            &request_id.0,
        );
    };
    if parsed.ms > 86_400_000 || parsed.scroll_pct > 100 {
        return error_json(
            StatusCode::UNPROCESSABLE_ENTITY,
            "stats.bad_beacon",
            &request_id.0,
        );
    }

    let (device, set_cookie) = if let Some(existing) = parse_device_cookie(&headers) {
        (existing, None)
    } else {
        let mut bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut bytes);
        let encoded = URL_SAFE_NO_PAD.encode(bytes);
        let cookie = format!(
            "vc_dev={encoded}; HttpOnly; Secure; SameSite=Lax; Path=/api/v1/reads; Max-Age=34560000"
        );
        (DeviceKey(bytes), Some(cookie))
    };

    let ip = client_ip.map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |Extension(c)| c.0);
    let viewer = viewer_key(
        &Actor::Guest {
            device: Some(device),
        },
        ip,
    );
    let outcome = aggregator().ingest(ReadBeacon {
        chapter_id: ChapterId::from_uuid(parsed.chapter_id),
        viewer,
        at: state.clock.now(),
    });
    if outcome == IngestOutcome::FlushNeeded {
        notify_flush();
    }

    let mut resp = StatusCode::NO_CONTENT.into_response();
    if let Some(cookie) = set_cookie
        && let Ok(val) = cookie.parse()
    {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

#[must_use]
pub fn openapi() -> OpenApi {
    let op = OperationBuilder::new()
        .response(
            "204",
            ResponseBuilder::new().description("Accepted").build(),
        )
        .response(
            "403",
            ResponseBuilder::new().description("Foreign origin").build(),
        )
        .response(
            "413",
            ResponseBuilder::new().description("Body too large").build(),
        )
        .response(
            "422",
            ResponseBuilder::new()
                .description("Malformed beacon")
                .build(),
        )
        .build();
    let item = PathItemBuilder::new()
        .operation(HttpMethod::Post, op)
        .build();
    OpenApiBuilder::new()
        .paths(PathsBuilder::new().path("/api/v1/reads", item).build())
        .build()
}
