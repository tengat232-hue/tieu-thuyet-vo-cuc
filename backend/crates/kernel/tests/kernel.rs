use kernel::{AppError, Clock, FixedClock, StoryId, SystemClock, Timestamp, UserId};
use std::str::FromStr;
use std::time::Duration;

#[test]
fn ids_uuidv7_version() {
    let id = UserId::new();
    assert_eq!(id.to_string().chars().nth(14), Some('7'));
}

#[test]
fn ids_roundtrip_string() {
    let id = StoryId::new();
    assert_eq!(StoryId::from_str(&id.to_string()).unwrap(), id);
}

#[test]
fn ids_serde_as_string() {
    let id = UserId::new();
    let json = serde_json::to_string(&id).unwrap();
    assert_eq!(json, format!("\"{id}\""));
    assert_eq!(serde_json::from_str::<UserId>(&json).unwrap(), id);
}

#[test]
fn time_serializes_utc_z() {
    let ts: Timestamp = serde_json::from_str("\"2026-12-19T10:00:00Z\"").unwrap();
    assert_eq!(
        serde_json::to_string(&ts).unwrap(),
        "\"2026-12-19T10:00:00Z\""
    );
}

#[test]
fn time_offset_input_normalised_to_utc() {
    let ts: Timestamp = serde_json::from_str("\"2026-12-19T17:00:00+07:00\"").unwrap();
    assert_eq!(
        serde_json::to_string(&ts).unwrap(),
        "\"2026-12-19T10:00:00Z\""
    );
}

#[test]
fn clock_fixed_advances() {
    let start: Timestamp = serde_json::from_str("\"2026-12-19T10:00:00Z\"").unwrap();
    let clock = FixedClock::new(start);
    assert_eq!(clock.now(), start);
    clock.advance(Duration::from_secs(90));
    assert_eq!(
        serde_json::to_string(&clock.now()).unwrap(),
        "\"2026-12-19T10:01:30Z\""
    );
    let _ = SystemClock.now();
}

#[test]
fn error_display_hides_source() {
    let err = AppError::internal(anyhow::anyhow!("db password hunter2"));
    let shown = err.to_string();
    assert!(!shown.contains("hunter2"), "display leaked source: {shown}");
    assert!(shown.contains("500"));
}

#[test]
fn error_constructors_set_status() {
    assert_eq!(AppError::not_found("story.not_found").status, 404);
    assert_eq!(
        AppError::invalid("story.invalid", std::collections::BTreeMap::default()).status,
        422
    );
    assert_eq!(AppError::forbidden("auth.forbidden").status, 403);
    assert_eq!(AppError::conflict("story.conflict").status, 409);
    assert_eq!(AppError::internal(anyhow::anyhow!("x")).status, 500);
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("title".to_string(), "required");
    let err = AppError::invalid("story.invalid", fields);
    assert_eq!(err.fields.unwrap().get("title"), Some(&"required"));
    assert!(AppError::internal(anyhow::anyhow!("x")).source.is_some());
    assert!(AppError::not_found("story.not_found").source.is_none());
}

#[tokio::test]
async fn ids_sqlx_roundtrip_uuid() {
    let Ok(url) = std::env::var("VOCUC_TEST_DATABASE_URL") else {
        eprintln!("skip: VOCUC_TEST_DATABASE_URL not set");
        return;
    };
    let pool = sqlx::PgPool::connect(&url).await.unwrap();
    let id = UserId::new();
    let back: UserId = sqlx::query_scalar("SELECT $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(back, id);
}
