//! The one cache of this process (PL-02, ALGORITHMS-R1 section 3, ADR-005, ADR-027).
//!
//! `moka` keeps at most 64 MB, starts one loader per key and forgets each entry after its
//! lifetime, which is up to 10% shorter or longer so that entries made together do not all
//! end together.
//!
//! **Removal.** Every key has a version, and an entry is stored under key and version.
//! [`Cache::invalidate`] raises the version, so nobody finds the entry any more, whether it
//! was there already or a late loader stores it afterwards. A loader that was overtaken
//! loads again. The versions are a fixed table of counters that never go back: several keys
//! may share one counter, which costs an extra load and never gives an old answer.

use std::any::Any;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use kernel::AppError;
use rand::Rng as _;
use serde::Serialize;

const CAPACITY_BYTES: u64 = 64 * 1024 * 1024;
/// What an entry needs besides its key and its value, about.
const ENTRY_BYTES: usize = 256;
/// 512 KB of counters.
const VERSIONS: usize = 65_536;

/// The cache of this process. Keys look like `vc:<module>:<entity>:<id>`.
pub fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Cache::with_capacity(CAPACITY_BYTES))
}

type Versioned = (String, u64);

#[derive(Clone)]
struct Entry {
    value: Arc<dyn Any + Send + Sync>,
    lifetime: Duration,
    bytes: u32,
}

struct Lifetime;

impl moka::Expiry<Versioned, Entry> for Lifetime {
    fn expire_after_create(&self, _: &Versioned, entry: &Entry, _: Instant) -> Option<Duration> {
        Some(entry.lifetime)
    }
}

pub struct Cache {
    entries: moka::future::Cache<Versioned, Entry>,
    versions: Vec<AtomicU64>,
    hasher: RandomState,
}

impl Cache {
    fn with_capacity(bytes: u64) -> Self {
        Self {
            entries: moka::future::Cache::builder()
                .max_capacity(bytes)
                .weigher(|_, entry: &Entry| entry.bytes)
                .expire_after(Lifetime)
                .build(),
            versions: (0..VERSIONS).map(|_| AtomicU64::new(0)).collect(),
            hasher: RandomState::new(),
        }
    }

    fn version(&self, key: &str) -> &AtomicU64 {
        // The remainder is below 65,536, so the fallback is never used.
        let number = self.hasher.hash_one(key) % VERSIONS as u64;
        &self.versions[usize::try_from(number).unwrap_or_default()]
    }

    /// The value of `key`, at most about `ttl` old. Without one, `load` runs, once for all
    /// callers that wait for the same key; they also share its error. An error is not kept.
    ///
    /// `load` runs again when [`invalidate`](Self::invalidate) overtakes it, so after a
    /// removal nobody gets an answer from before it.
    ///
    /// # Errors
    /// The error of `load`, or an internal one when the value cannot be serialised or `key`
    /// is in use for another type.
    pub async fn get_or_load<T, F, Loading>(
        &self,
        key: &str,
        ttl: Duration,
        load: F,
    ) -> Result<Arc<T>, AppError>
    where
        T: Serialize + Send + Sync + 'static,
        F: Fn() -> Loading,
        Loading: Future<Output = Result<T, AppError>>,
    {
        let version = self.version(key);
        loop {
            let before = version.load(Ordering::SeqCst);
            let entry = self
                .entries
                .try_get_with((key.to_owned(), before), async {
                    Entry::new(key, load().await?, with_jitter(ttl))
                })
                .await
                .map_err(|error| shared_error(&error))?;
            if version.load(Ordering::SeqCst) == before {
                return entry.value.downcast::<T>().map_err(|_| {
                    AppError::internal(anyhow::anyhow!("cache key {key} has another type"))
                });
            }
        }
    }

    /// Makes everybody load `key` again. **Call it after the commit**: a loader between an
    /// earlier call and the commit would store the old value.
    pub fn invalidate(&self, key: &str) {
        self.version(key).fetch_add(1, Ordering::SeqCst);
    }
}

impl Entry {
    fn new<T>(key: &str, value: T, lifetime: Duration) -> Result<Self, AppError>
    where
        T: Serialize + Send + Sync + 'static,
    {
        let json = serde_json::to_vec(&value).map_err(|e| AppError::internal(e.into()))?;
        let bytes = [key.len(), json.len(), ENTRY_BYTES].iter().sum::<usize>();
        Ok(Self {
            value: Arc::new(value),
            lifetime,
            bytes: u32::try_from(bytes).unwrap_or(u32::MAX),
        })
    }
}

/// `ttl`, up to 10% shorter or longer.
fn with_jitter(ttl: Duration) -> Duration {
    ttl.mul_f64(rand::thread_rng().gen_range(0.9..=1.1))
}

/// Everybody who waited for a load gets its error; `AppError` itself cannot be cloned.
fn shared_error(error: &AppError) -> AppError {
    AppError {
        code: error.code,
        status: error.status,
        fields: error.fields.clone(),
        source: error
            .source
            .as_ref()
            .map(|cause| anyhow::anyhow!("{cause:#}")),
        details: error.details.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;

    const LONG: Duration = Duration::from_secs(60);

    async fn put(cache: &Cache, key: &str, value: &str) -> Arc<String> {
        let load = || async { Ok(value.to_owned()) };
        cache.get_or_load(key, LONG, load).await.unwrap()
    }

    #[test]
    fn ttl_jitter_within_10_percent() {
        let ttl = Duration::from_secs(100);
        let all: Vec<f64> = (0..2_000).map(|_| with_jitter(ttl).as_secs_f64()).collect();
        assert!(all.iter().all(|s| (90.0..=110.0).contains(s)));
        assert!(all.iter().any(|s| *s < 92.0) && all.iter().any(|s| *s > 108.0));
    }

    #[tokio::test]
    async fn an_entry_ends_after_its_lifetime() {
        let cache = Cache::with_capacity(CAPACITY_BYTES);
        let loads = AtomicUsize::new(0);
        let ttl = Duration::from_millis(300);
        let load = || async { Ok(loads.fetch_add(1, Ordering::SeqCst)) };
        for _ in 0..3 {
            assert_eq!(*cache.get_or_load("vc:t:t:1", ttl, load).await.unwrap(), 0);
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(*cache.get_or_load("vc:t:t:1", ttl, load).await.unwrap(), 1);
    }

    /// Far more keys than fit: the weight stays below the limit, and the cache is used.
    #[tokio::test]
    async fn memory_bounded() {
        let limit = CAPACITY_BYTES / 64;
        let cache = Cache::with_capacity(limit);
        let value = "x".repeat(1_000);
        for n in 0..15_000 {
            put(&cache, &format!("vc:t:t:{n}"), &value).await;
            if n % 1_000 == 999 {
                cache.entries.run_pending_tasks().await;
                assert!(cache.entries.weighted_size() <= limit);
            }
        }
        assert!(cache.entries.weighted_size() > limit / 2);
        assert_eq!(CAPACITY_BYTES, 67_108_864);
    }

    #[test]
    fn weight_is_key_value_and_overhead() {
        let entry = Entry::new("12345", "abc", LONG).unwrap();
        assert_eq!(entry.bytes, 5 + 5 + 256);
    }

    #[tokio::test]
    async fn waiting_callers_share_the_error() {
        let cache = Cache::with_capacity(CAPACITY_BYTES);
        let loads = AtomicUsize::new(0);
        let load = || async {
            loads.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            let fields = BTreeMap::from([("a".to_owned(), "too_short")]);
            Err::<u8, _>(AppError {
                source: Some(anyhow::anyhow!("inner").context("outer")),
                ..AppError::invalid("t.broken", fields).with_details(serde_json::json!([1]))
            })
        };
        let call = || cache.get_or_load("vc:t:t:2", LONG, load);
        let (first, second) = futures::join!(call(), call());
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        for error in [first.unwrap_err(), second.unwrap_err()] {
            assert_eq!((error.code, error.status), ("t.broken", 422));
            assert_eq!(error.fields.unwrap()["a"], "too_short");
            assert_eq!(error.details, Some(serde_json::json!([1])));
            assert_eq!(error.source.unwrap().to_string(), "outer: inner");
        }
    }

    #[tokio::test]
    async fn a_key_has_one_type() {
        let cache = Cache::with_capacity(CAPACITY_BYTES);
        assert_eq!(*put(&cache, "vc:t:t:3", "text").await, "text");
        let other = cache.get_or_load("vc:t:t:3", LONG, || async { Ok(1_u8) });
        assert_eq!(other.await.unwrap_err().code, "internal.error");
    }

    #[tokio::test]
    async fn a_value_must_be_serialisable() {
        let cache = Cache::with_capacity(CAPACITY_BYTES);
        let load = || async { Ok(BTreeMap::from([(vec![1_u8], 1_u8)])) };
        let refused = cache.get_or_load("vc:t:t:4", LONG, load).await;
        assert_eq!(refused.unwrap_err().code, "internal.error");
    }
}
