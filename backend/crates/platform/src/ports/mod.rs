//! Minimal reference implementation of `platform::ports` for M0-30 verify branch (DO NOT MERGE).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kernel::CacheTag;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use url::Url;

use crate::{Config, Secret};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RETRIES: usize = 2;
const WARM_CONCURRENCY: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WarmReport {
    pub ok: u32,
    pub failed: Vec<(String, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortError {
    Unavailable(String),
    Rejected(u16),
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "port unavailable: {msg}"),
            Self::Rejected(status) => write!(f, "port rejected request with status {status}"),
        }
    }
}

impl std::error::Error for PortError {}

#[async_trait]
pub trait PageRevalidator: Send + Sync {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError>;
    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError>;
}

#[derive(Serialize)]
struct RevalidateBody {
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct RevalidateResponse {
    revalidated: u32,
}

pub struct NextJsRevalidator {
    client: reqwest::Client,
    revalidate_url: Url,
    revalidate_secret: Secret<String>,
    warm_base_url: Option<Url>,
}

impl fmt::Debug for NextJsRevalidator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NextJsRevalidator")
            .field("revalidate_url", &self.revalidate_url.as_str())
            .field("revalidate_secret", &self.revalidate_secret)
            .field(
                "warm_base_url",
                &self.warm_base_url.as_ref().map(Url::as_str),
            )
            .finish_non_exhaustive()
    }
}

impl NextJsRevalidator {
    pub fn new(
        revalidate_url: Url,
        revalidate_secret: Secret<String>,
        warm_base_url: Option<Url>,
    ) -> Self {
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("build reqwest client");
        Self {
            client,
            revalidate_url,
            revalidate_secret,
            warm_base_url,
        }
    }
}

#[async_trait]
impl PageRevalidator for NextJsRevalidator {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        if tags.is_empty() {
            return Ok(0);
        }
        let body = RevalidateBody {
            tags: tags.iter().map(ToString::to_string).collect(),
        };
        let auth = format!("Bearer {}", self.revalidate_secret.expose());
        let mut last_err = String::new();

        for attempt in 0..=MAX_RETRIES {
            tracing::debug!(attempt, tag_count = body.tags.len(), "sending revalidate");
            let resp = self
                .client
                .post(self.revalidate_url.clone())
                .header("authorization", &auth)
                .json(&body)
                .send()
                .await;

            match resp {
                Ok(r) => {
                    let status = r.status();
                    if status.is_success() {
                        let parsed: RevalidateResponse = r
                            .json()
                            .await
                            .map_err(|e| PortError::Unavailable(format!("bad response: {e}")))?;
                        return Ok(parsed.revalidated);
                    }
                    let code = status.as_u16();
                    if code == 401 || code == 422 {
                        return Err(PortError::Rejected(code));
                    }
                    if status.is_server_error() {
                        last_err = format!("upstream status {code}");
                    } else {
                        return Err(PortError::Rejected(code));
                    }
                }
                Err(e) => {
                    last_err = format!("request failed: {e}");
                }
            }

            if attempt < MAX_RETRIES {
                tokio::time::sleep(Duration::from_millis(50 * (attempt as u64 + 1))).await;
            }
        }

        Err(PortError::Unavailable(last_err))
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        let Some(base) = self.warm_base_url.as_ref() else {
            return Ok(WarmReport::default());
        };
        let base_str = base.as_str().trim_end_matches('/').to_owned();
        let sem = Arc::new(Semaphore::new(WARM_CONCURRENCY));
        let mut set = JoinSet::new();

        for path in paths {
            let permit = sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| PortError::Unavailable(e.to_string()))?;
            let client = self.client.clone();
            let target = format!("{base_str}{path}");
            let path_owned = path.clone();
            set.spawn(async move {
                let _permit = permit;
                let res = client.get(target).send().await;
                match res {
                    Ok(r) if r.status().is_success() => Ok(()),
                    Ok(r) => Err((path_owned, r.status().as_u16())),
                    Err(_) => Err((path_owned, 0)),
                }
            });
        }

        let mut report = WarmReport::default();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(())) => report.ok += 1,
                Ok(Err(pair)) => report.failed.push(pair),
                Err(e) => return Err(PortError::Unavailable(e.to_string())),
            }
        }
        Ok(report)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopRevalidator;

#[async_trait]
impl PageRevalidator for NoopRevalidator {
    async fn revalidate(&self, _tags: &[CacheTag]) -> Result<u32, PortError> {
        Ok(0)
    }

    async fn warm(&self, _paths: &[String]) -> Result<WarmReport, PortError> {
        Ok(WarmReport::default())
    }
}

#[cfg(feature = "testing")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Revalidate(Vec<CacheTag>),
    Warm(Vec<String>),
}

#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub struct FakeRevalidator {
    pub calls: std::sync::Mutex<Vec<Call>>,
}

#[cfg(feature = "testing")]
#[async_trait]
impl PageRevalidator for FakeRevalidator {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(Call::Revalidate(tags.to_vec()));
        Ok(u32::try_from(tags.len()).unwrap_or(u32::MAX))
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        self.calls
            .lock()
            .expect("calls lock")
            .push(Call::Warm(paths.to_vec()));
        Ok(WarmReport {
            ok: u32::try_from(paths.len()).unwrap_or(u32::MAX),
            failed: Vec::new(),
        })
    }
}

pub struct Ports {
    pub page_revalidator: Arc<dyn PageRevalidator>,
}

impl Ports {
    pub fn from_config(config: &Config) -> Self {
        let page_revalidator: Arc<dyn PageRevalidator> = match (
            config.revalidate_url.as_ref(),
            config.revalidate_secret.as_ref(),
        ) {
            (Some(url), Some(secret)) => Arc::new(NextJsRevalidator::new(
                url.clone(),
                secret.clone(),
                config.warm_base_url.clone(),
            )),
            _ => Arc::new(NoopRevalidator),
        };
        Self { page_revalidator }
    }
}
