//! Authentication middleware.
//!
//! - [`require_auth`]: rejects requests without a valid Bearer token (401).
//!   Inserts the [`Actor`] into request extensions.
//! - [`optional_auth`]: parses a Bearer token when present; inserts the
//!   [`Actor`] on success, otherwise lets the request through anonymously.
//!   Used by public endpoints that personalize for logged-in users.

use axum::{
    extract::{FromRequestParts, Request},
    http::{header::AUTHORIZATION, request::Parts, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::{convert::Infallible, sync::Arc};
use ttvc_app::tokens::decode_access_token;
use ttvc_domain::Actor;

use crate::{
    error::{ApiError, RequestId},
    state::AppState,
};

fn bearer_token(req: &Request) -> Option<String> {
    req.headers()
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(|s| s.to_string())
}

fn unauthorized(req_id: &RequestId) -> Response {
    let body = json!({
        "error": {
            "code": "UNAUTHORIZED",
            "message": "chưa xác thực",
            "request_id": req_id.0,
        }
    });
    (StatusCode::UNAUTHORIZED, Json(body)).into_response()
}

fn request_id_of(req: &Request) -> RequestId {
    req.extensions()
        .get::<RequestId>()
        .cloned()
        .unwrap_or_else(|| RequestId("unknown".to_string()))
}

pub async fn require_auth(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    let req_id = request_id_of(&req);
    match bearer_token(&req) {
        Some(token) => match decode_access_token(&token, &state.config) {
            Ok((user_id, role)) => {
                req.extensions_mut().insert(Actor { user_id, role });
                next.run(req).await
            }
            Err(_) => unauthorized(&req_id),
        },
        None => unauthorized(&req_id),
    }
}

pub async fn optional_auth(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    if let Some(token) = bearer_token(&req) {
        if let Ok((user_id, role)) = decode_access_token(&token, &state.config) {
            req.extensions_mut().insert(Actor { user_id, role });
        }
        // Invalid tokens on public endpoints are ignored (treated as anonymous).
    }
    next.run(req).await
}

/// Extractor for the authenticated actor on protected routes.
#[derive(Debug, Clone)]
pub struct Auth(pub Actor);

impl<S> FromRequestParts<S> for Auth
where
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let req_id = parts
            .extensions
            .get::<RequestId>()
            .cloned()
            .unwrap_or_else(|| RequestId("unknown".to_string()));
        parts
            .extensions
            .get::<Actor>()
            .cloned()
            .map(Auth)
            .ok_or(ApiError(req_id, ttvc_domain::AppError::Unauthorized))
    }
}

/// Extractor for public routes: `Some(actor)` when a valid token was parsed.
#[derive(Debug, Clone)]
pub struct MaybeAuth(pub Option<Actor>);

impl<S> FromRequestParts<S> for MaybeAuth
where
    S: Send + Sync,
{
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(MaybeAuth(parts.extensions.get::<Actor>().cloned()))
    }
}
