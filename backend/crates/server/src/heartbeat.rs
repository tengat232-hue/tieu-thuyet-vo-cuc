//! Signal to an outside service (OP-02): somebody notices when this machine is silent.
#![allow(clippy::pedantic)]

use std::time::Duration;

use platform::{Db, Secret};
use tokio_util::sync::CancellationToken;
use url::Url;

pub const EVERY: Duration = Duration::from_secs(300);

async fn healthy(db: &Db) -> anyhow::Result<()> {
    let mut conn = db.acquire().await?;
    let query = sqlx::query("select 1").execute(&mut *conn);
    tokio::time::timeout(Duration::from_secs(5), query).await??;
    Ok(())
}

/// The address is a secret: no error may name it.
async fn signal(client: &reqwest::Client, url: &Secret<Url>) -> Result<(), String> {
    let answer = client.get(url.expose().clone()).header("x-site", "a").send().await;
    let status = answer
        .map_err(|e| format!("{:#}", anyhow::Error::from(e.without_url())))?
        .status();
    if status.is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {}", status.as_u16()))
    }
}

async fn signals(db: &Db, url: &Secret<Url>, every: Duration) {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(3))
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("a web client needs no settings");
    let mut down = false;
    loop {
        match healthy(db).await {
            Ok(()) => {
                if std::mem::take(&mut down) {
                    tracing::info!("heartbeat works again");
                }
                if let Err(error) = signal(&client, url).await {
                    tracing::warn!(error, "heartbeat could not be sent");
                }
            }
            Err(e) => {
                if !std::mem::replace(&mut down, true) {
                    tracing::warn!(error = format!("{e:#}"), "heartbeat stopped");
                }
            }
        }
        tokio::time::sleep(every).await;
    }
}

/// A signal at once and then one for each `every`, while the database answers.
pub async fn run(db: Db, url: Secret<Url>, every: Duration, shutdown: CancellationToken) {
    tokio::select! {
        () = signals(&db, &url, every) => {}
        () = shutdown.cancelled() => {}
    }
}
