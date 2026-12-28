//! The signal to the outside service (OP-02): every five minutes while the
//! worker and the database run, so somebody notices when the whole machine
//! is silent. The address is a secret and carries no data.

use std::time::Duration;

use platform::{Db, Secret};
use tokio_util::sync::CancellationToken;
use url::Url;

/// How often the signal is sent.
pub const EVERY: Duration = Duration::from_secs(300);

/// First signal at once, then one for each `every`. Before each signal a
/// query must succeed; after an outage the next signal comes by itself.
/// An outage is one line, and one when it works again.
pub async fn run(db: Db, url: Secret<Url>, every: Duration, shutdown: CancellationToken) {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .user_agent("heartbeat")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let mut down = false;
    loop {
        if shutdown.is_cancelled() {
            break;
        }
        // A database that hangs must not hold the signal for ever.
        let healthy = tokio::time::timeout(Duration::from_secs(5), db.ping()).await;
        match healthy {
            Ok(Ok(())) => {
                if down {
                    down = false;
                    tracing::info!("heartbeat works again");
                }
                send(&client, url.expose()).await;
            }
            Ok(Err(e)) => {
                if !down {
                    down = true;
                    tracing::warn!(
                        error = %format!("{:#}", anyhow::Error::from(e)),
                        "heartbeat stopped"
                    );
                }
            }
            Err(_elapsed) => {
                if !down {
                    down = true;
                    tracing::warn!(
                        error = "the database did not answer within 5 s",
                        "heartbeat stopped"
                    );
                }
            }
        }
        tokio::select! {
            () = shutdown.cancelled() => break,
            () = tokio::time::sleep(every) => {}
        }
    }
}

/// `GET` without a body and without redirects, given up after 10 s. The
/// address is in no line.
async fn send(client: &reqwest::Client, url: &Url) {
    match client.get(url.clone()).send().await {
        Ok(answer) if answer.status().is_success() => {}
        Ok(answer) => {
            tracing::warn!(
                error = %format!("HTTP {}", answer.status().as_u16()),
                "heartbeat could not be sent"
            );
        }
        Err(e) => {
            let reason = if e.is_timeout() {
                "no answer within 10 s"
            } else if e.is_connect() {
                "could not connect"
            } else {
                "the request failed"
            };
            tracing::warn!(error = reason, "heartbeat could not be sent");
        }
    }
}
