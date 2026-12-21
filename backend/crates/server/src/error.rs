//! JSON error envelope helper (API.md §1, M0-06 verify stub).

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::{AppError, RequestId};
use serde_json::{Map, Value};

pub fn envelope_response(
    status: StatusCode,
    code: &str,
    message: &str,
    request_id: &str,
    fields: Option<&Map<String, Value>>,
) -> Response {
    let mut inner = Map::new();
    inner.insert("code".to_owned(), Value::String(code.to_owned()));
    inner.insert("message".to_owned(), Value::String(message.to_owned()));
    inner.insert(
        "requestId".to_owned(),
        Value::String(request_id.to_owned()),
    );
    if let Some(f) = fields {
        inner.insert("fields".to_owned(), Value::Object(f.clone()));
    }
    let mut root = Map::new();
    root.insert("error".to_owned(), Value::Object(inner));
    (status, Json(Value::Object(root))).into_response()
}

pub fn error_response(err: AppError, request_id: &RequestId) -> Response {
    let status = StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let fields = err.fields.as_ref().map(|map| {
        map.iter()
            .map(|(k, v)| (k.clone(), Value::String((*v).to_owned())))
            .collect::<Map<String, Value>>()
    });
    envelope_response(
        status,
        err.code,
        &err.to_string(),
        &request_id.0,
        fields.as_ref(),
    )
}
