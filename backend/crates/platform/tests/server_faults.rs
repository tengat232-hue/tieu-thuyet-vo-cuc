//! M0-06a: the error envelope and its log event, the log level, the connect error.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex};

use kernel::{AppError, RequestId};
use platform::http::error_response;
use platform::{Config, Db};
use serde_json::Value;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Status, JSON body and log events of one `error_response` call.
async fn answer(err: &AppError) -> (u16, Value, Vec<Value>) {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = platform::json_subscriber("trace", move || writer.clone());
    let response = tracing::subscriber::with_default(subscriber, || {
        error_response(err, &RequestId("own-1".to_owned()))
    });
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 10_000)
        .await
        .unwrap();
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    let events = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (status, serde_json::from_slice(&body).unwrap(), events)
}

#[tokio::test]
async fn a_server_fault_is_logged_once_and_answered_without_its_cause() {
    let err = AppError::internal(anyhow::anyhow!("disk full").context("cannot save"));
    let (status, body, events) = answer(&err).await;
    assert_eq!(status, 500);
    assert_eq!(
        body,
        serde_json::json!({"error": {
            "code": "internal.error", "message": "internal.error", "requestId": "own-1"
        }})
    );
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["level"], "ERROR");
    assert_eq!(events[0]["request_id"], "own-1");
    assert_eq!(events[0]["code"], "internal.error");
    assert_eq!(events[0]["cause"], "cannot save: disk full");
}

#[tokio::test]
async fn client_errors_log_nothing_even_with_a_source() {
    let mut err = AppError::invalid(
        "own.invalid",
        BTreeMap::from([("title".to_owned(), "too_short")]),
    );
    err.source = Some(anyhow::anyhow!("detail"));
    let (status, body, events) = answer(&err).await;
    assert_eq!(status, 422);
    assert_eq!(body["error"]["fields"]["title"], "too_short");
    assert_eq!(events, Vec::<Value>::new());
}

#[tokio::test]
async fn a_server_error_without_a_source_logs_nothing() {
    let mut err = AppError::not_found("own.unavailable");
    err.status = 503;
    let (status, _, events) = answer(&err).await;
    assert_eq!(status, 503);
    assert_eq!(events, Vec::<Value>::new());
}

fn config(database_url: &str, log_level: &str) -> Result<Config, platform::ConfigError> {
    Config::from_map(&HashMap::from([
        ("VOCUC_DATABASE_URL".to_owned(), database_url.to_owned()),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://thuvienvocuc.example".to_owned(),
        ),
        ("VOCUC_LOG_LEVEL".to_owned(), log_level.to_owned()),
    ]))
}

#[test]
fn the_log_level_needs_a_level() {
    for good in [
        "error",
        "warn",
        "Info",
        "debug",
        "trace",
        "off",
        "sqlx=warn,info",
    ] {
        assert!(config("postgres://u@localhost/x", good).is_ok(), "{good}");
    }
    for bad in [
        "warning",
        "3",
        "info,",
        "info, warn",
        "sqlx=warn",
        "info,sqlx",
        "info,sqlx=loud",
    ] {
        let error = config("postgres://u@localhost/x", bad)
            .err()
            .unwrap_or_else(|| panic!("{bad} was accepted"));
        assert_eq!(error.problems.len(), 1, "{error}");
    }
}

#[tokio::test]
async fn connect_names_a_refused_connection_without_the_password() {
    let port = {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        free.local_addr().unwrap().port()
    };
    let url = format!("postgres://vocuc:own-secret@127.0.0.1:{port}/vocuc");
    let error = Db::connect(&config(&url, "info").unwrap())
        .await
        .expect_err("nothing listens there");
    let shown = format!("{:#}", anyhow::Error::from(error));
    assert!(shown.contains("refused"), "{shown}");
    assert!(!shown.contains("own-secret"), "{shown}");
}
