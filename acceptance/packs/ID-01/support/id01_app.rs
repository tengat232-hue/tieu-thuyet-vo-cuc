//! Shared by the acceptance tests of ID-01 in `identity`: the parts of this crate behind its
//! session layer. This crate may not depend on `server`, and a mutant is judged only by the
//! tests of its own crate, so these tests build the way to the handlers themselves. The
//! tests in `server` use the real application.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/`.

use std::net::{IpAddr, Ipv4Addr};

use axum::Router;
use axum::extract::Request;
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::Response;
use identity::api::{PARTS, session_layer};
use kernel::{RequestId, UserId};
use platform::http::ClientIp;
use platform::{AppState, ModuleDef};

pub fn modules() -> Vec<ModuleDef> {
    let mut modules = vec![identity::module()];
    modules.extend_from_slice(PARTS);
    modules
}

/// What `server` says about every request: its number, and the address nginx has seen.
async fn arrive(mut request: Request, next: Next) -> Response {
    let address = request
        .headers()
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let id = UserId::new().to_string();
    let number = id.parse().expect("a header");
    request.extensions_mut().insert(ClientIp(address));
    request.extensions_mut().insert(RequestId(id));
    let mut response = next.run(request).await;
    response.headers_mut().insert("x-request-id", number);
    response
}

pub fn router(state: AppState, modules: &[ModuleDef]) -> Router {
    let mut api = Router::new();
    for module in modules {
        api = (module.routes)(api);
    }
    Router::new()
        .nest(
            "/api/v1",
            api.layer(from_fn_with_state(state.clone(), session_layer)),
        )
        .layer(from_fn(arrive))
        .with_state(state)
}
