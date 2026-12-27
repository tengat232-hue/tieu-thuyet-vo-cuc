//! Page revalidation port, Next.js adapter, noop and fake (M0-30,
//! INTEGRATION section 8.4).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use kernel::CacheTag;
use url::Url;

use crate::config::Secret;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WarmReport {
    pub ok: u32,
    pub failed: Vec<(String, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortError {
    Unavailable(String),
    Rejected(u16),
    /// The input can never be accepted; the text says what is wrong, not the value.
    Invalid(&'static str),
    /// The disk has no space left, or too little to go on writing.
    StorageFull,
}

impl PortError {
    /// Can the same call succeed later? A job repeats it then.
    #[must_use]
    pub fn is_repeatable(&self) -> bool {
        matches!(self, Self::Unavailable(_) | Self::StorageFull)
    }
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) => write!(f, "revalidator unavailable: {message}"),
            Self::Rejected(status) => write!(f, "revalidator rejected request: HTTP {status}"),
            Self::Invalid(what) => write!(f, "invalid input: {what}"),
            Self::StorageFull => f.write_str("storage full"),
        }
    }
}

impl std::error::Error for PortError {}

#[async_trait::async_trait]
pub trait PageRevalidator: Send + Sync {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError>;
    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError>;
}

/// Pauses before the first and second retry of `revalidate` (spec M0-30, owner decision 2026-12-22).
/// Rejections (401/422) are never retried, so they never pause.
const RETRY_PAUSES: [Duration; 2] = [Duration::from_millis(100), Duration::from_millis(200)];

pub struct NextJsRevalidator {
    client: reqwest::Client,
    revalidate_url: Url,
    revalidate_secret: Secret<String>,
    warm_base_url: Option<Url>,
}

impl fmt::Debug for NextJsRevalidator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NextJsRevalidator")
            .field("revalidate_url", &self.revalidate_url)
            .field("revalidate_secret", &"***")
            .field("warm_base_url", &self.warm_base_url)
            .finish_non_exhaustive()
    }
}

impl NextJsRevalidator {
    #[must_use]
    pub fn new(
        revalidate_url: Url,
        revalidate_secret: Secret<String>,
        warm_base_url: Option<Url>,
    ) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            client,
            revalidate_url,
            revalidate_secret,
            warm_base_url,
        }
    }

    async fn revalidate_once(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        let body = serde_json::json!({
            "tags": tags.iter().map(ToString::to_string).collect::<Vec<_>>(),
        });
        let response = self
            .client
            .post(self.revalidate_url.clone())
            .bearer_auth(self.revalidate_secret.expose())
            .json(&body)
            .send()
            .await
            .map_err(|e| PortError::Unavailable(e.to_string()))?;
        let status = response.status();
        if status.as_u16() == 401 || status.as_u16() == 422 {
            return Err(PortError::Rejected(status.as_u16()));
        }
        if !status.is_success() {
            return Err(PortError::Unavailable(format!("HTTP {status}")));
        }
        let parsed: serde_json::Value = response
            .json()
            .await
            .map_err(|e| PortError::Unavailable(e.to_string()))?;
        parsed
            .get("revalidated")
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| PortError::Unavailable("missing revalidated count".to_owned()))
    }
}

#[async_trait::async_trait]
impl PageRevalidator for NextJsRevalidator {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        if tags.is_empty() {
            return Ok(0);
        }
        let mut last = PortError::Unavailable("no attempt made".to_owned());
        // One attempt, then one retry after each pause (spec M0-30: 100 ms, then 200 ms).
        for attempt in 0..=RETRY_PAUSES.len() {
            if attempt > 0 {
                tokio::time::sleep(RETRY_PAUSES[attempt - 1]).await;
            }
            match self.revalidate_once(tags).await {
                Ok(n) => return Ok(n),
                Err(PortError::Rejected(status)) => return Err(PortError::Rejected(status)),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        let Some(base) = &self.warm_base_url else {
            return Ok(WarmReport::default());
        };
        let base = base.as_str().trim_end_matches('/').to_owned();
        let semaphore = Arc::new(tokio::sync::Semaphore::new(4));
        let mut tasks = tokio::task::JoinSet::new();
        for path in paths {
            let permit = Arc::clone(&semaphore);
            let client = self.client.clone();
            let url = format!("{base}{path}");
            let path = path.clone();
            tasks.spawn(async move {
                let _permit = permit.acquire_owned().await;
                match client.get(&url).send().await {
                    Ok(response) if response.status().is_success() => (path, None),
                    Ok(response) => (path, Some(response.status().as_u16())),
                    Err(_) => (path, Some(0)),
                }
            });
        }
        let mut report = WarmReport::default();
        while let Some(joined) = tasks.join_next().await {
            if let Ok((path, failure)) = joined {
                match failure {
                    None => report.ok += 1,
                    Some(status) => report.failed.push((path, status)),
                }
            }
        }
        report.failed.sort();
        Ok(report)
    }
}

#[derive(Debug, Default)]
pub struct NoopRevalidator;

#[async_trait::async_trait]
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
#[async_trait::async_trait]
impl PageRevalidator for FakeRevalidator {
    async fn revalidate(&self, tags: &[CacheTag]) -> Result<u32, PortError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Call::Revalidate(tags.to_vec()));
        Ok(u32::try_from(tags.len()).unwrap_or(u32::MAX))
    }

    async fn warm(&self, paths: &[String]) -> Result<WarmReport, PortError> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Call::Warm(paths.to_vec()));
        Ok(WarmReport {
            ok: u32::try_from(paths.len()).unwrap_or(u32::MAX),
            failed: Vec::new(),
        })
    }
}
