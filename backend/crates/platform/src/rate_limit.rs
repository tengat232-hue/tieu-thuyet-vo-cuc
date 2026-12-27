//! Rate limits (PL-02, ALGORITHMS-R1 section 1): GCRA with one number per key, the
//! theoretical arrival time (TAT), in a table with a fixed greatest size.
//!
//! A key whose TAT has passed behaves exactly like a key that is not in the table, so it can
//! be removed at any time. When a part of the table is full of live keys, a new key pushes out
//! the one with the smallest TAT of 8 random ones: that one gains at most its burst, once. A
//! new key is never refused because the table is full.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::http::Method;
use kernel::{Timestamp, UserId};
use rand::Rng as _;

const NANOS_PER_SECOND: i128 = 1_000_000_000;
const SHARDS: usize = 64;
/// 64 x 1,562 = 99,968 entries: at most 100,000 in the whole table.
const KEYS_PER_SHARD: usize = 1_562;
const SAMPLE: usize = 8;

/// Which limits a route has. The class follows from method and path, see [`rate_class`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateClass {
    Read,
    Auth,
    Write,
    Studio,
    Upload,
    Beacon,
    Staff,
}

/// The limits of one class: for an address, and for an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassQuotas {
    pub address: Quota,
    pub account: Quota,
}

impl RateClass {
    /// The numbers per address are high because a mobile network puts many readers behind
    /// one address.
    #[must_use]
    pub fn quotas(self) -> ClassQuotas {
        const MINUTE: Duration = Duration::from_mins(1);
        const DAY: Duration = Duration::from_hours(24);
        let (address, account) = match self {
            Self::Read | Self::Staff => ((600, MINUTE, 300), (300, MINUTE, 100)),
            Self::Auth => ((10, MINUTE, 10), (5, MINUTE, 5)),
            Self::Write => ((120, MINUTE, 60), (30, MINUTE, 30)),
            Self::Studio => ((480, MINUTE, 240), (120, MINUTE, 60)),
            Self::Upload => ((100, DAY, 100), (20, DAY, 20)),
            Self::Beacon => ((6_000, MINUTE, 2_000), (120, MINUTE, 60)),
        };
        let quota = |(count, per, burst)| Quota::new(count, per, burst);
        ClassQuotas {
            address: quota(address),
            account: quota(account),
        }
    }
}

/// The class of a route; `route` is its pattern without `/api/v1`. Every route has a class,
/// so a new one has a limit without a line in its module. The first match wins.
#[must_use]
pub fn rate_class(method: &Method, route: &str) -> RateClass {
    let below = |prefix: &str| route.starts_with(prefix);
    match (method.as_str(), route) {
        ("POST", "/media") => RateClass::Upload,
        ("POST", "/reads" | "/presence") | ("PUT", "/me/progress/{storyId}") => RateClass::Beacon,
        ("POST", "/auth/logout") => RateClass::Write,
        ("POST", "/me/password" | "/takedown-requests") | ("DELETE", "/me") => RateClass::Auth,
        ("POST", _) if below("/auth/") || below("/me/2fa/") => RateClass::Auth,
        _ if below("/studio/") => RateClass::Studio,
        _ if below("/mod/") || below("/admin/") => RateClass::Staff,
        ("GET" | "HEAD", _) => RateClass::Read,
        _ => RateClass::Write,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Who {
    V4([u8; 4]),
    /// The first 64 bits: a provider gives a whole /64 to one customer.
    V6([u8; 8]),
    Account(UserId),
}

/// Whose requests are counted together. The classes of one address or account count apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RateKey {
    class: RateClass,
    who: Who,
}

impl RateKey {
    #[must_use]
    pub fn address(class: RateClass, ip: IpAddr) -> Self {
        // An IPv4 address written as IPv6 is that IPv4 address.
        let who = match ip.to_canonical() {
            IpAddr::V4(ip) => Who::V4(ip.octets()),
            IpAddr::V6(ip) => {
                let mut prefix = [0; 8];
                prefix.copy_from_slice(&ip.octets()[..8]);
                Who::V6(prefix)
            }
        };
        Self { class, who }
    }

    #[must_use]
    pub const fn account(class: RateClass, user: UserId) -> Self {
        Self {
            class,
            who: Who::Account(user),
        }
    }
}

/// `count` requests in the time `per`, and at most `burst` at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    /// The time that one request costs, in nanoseconds.
    interval: i128,
    /// How far the TAT may lie in the future, in nanoseconds.
    tolerance: i128,
}

impl Quota {
    /// # Panics
    /// When `count` is 0.
    #[must_use]
    pub fn new(count: u32, per: Duration, burst: u32) -> Self {
        let interval = nanos(per / count);
        Self {
            interval,
            tolerance: interval * i128::from(burst.saturating_sub(1)),
        }
    }
}

fn nanos(time: Duration) -> i128 {
    i128::try_from(time.as_nanos()).unwrap_or(i128::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    /// The value of `Retry-After`: after this many whole seconds the request passes.
    Refused {
        retry_after_secs: u64,
    },
}

/// Where the counters are. Today in this process; Redis would be another implementation
/// (ADR-027).
pub trait RateLimitStore {
    /// Charges every key, or none of them when one has reached its limit.
    fn check(&self, keys: &[(RateKey, Quota)], now: Timestamp) -> Decision;
}

/// One of the parts of the table that are locked on their own.
#[derive(Default)]
struct Shard {
    /// Key and TAT. The list makes a random choice possible.
    entries: Vec<(RateKey, i128)>,
    places: HashMap<RateKey, usize>,
}

impl Shard {
    fn arrival(&self, key: &RateKey) -> Option<i128> {
        self.places.get(key).map(|place| self.entries[*place].1)
    }

    fn set_arrival(&mut self, key: RateKey, arrival: i128) {
        if let Some(place) = self.places.get(&key) {
            self.entries[*place].1 = arrival;
            return;
        }
        if self.entries.len() == KEYS_PER_SHARD {
            self.remove_one();
        }
        self.places.insert(key, self.entries.len());
        self.entries.push((key, arrival));
    }

    fn remove_one(&mut self) {
        let mut random = rand::thread_rng();
        let sample = [(); SAMPLE].map(|()| random.gen_range(0..self.entries.len()));
        let Some(place) = sample
            .into_iter()
            .min_by_key(|place| self.entries[*place].1)
        else {
            return;
        };
        let (removed, _) = self.entries.swap_remove(place);
        self.places.remove(&removed);
        // The last entry has moved to the free place.
        if let Some((moved, _)) = self.entries.get(place) {
            self.places.insert(*moved, place);
        }
    }
}

/// The counters of this process: 64 parts, at most 100,000 keys.
pub struct RateTable {
    shards: Vec<Mutex<Shard>>,
    /// With a random key of its own, so nobody can aim at one part of the table.
    hasher: RandomState,
}

impl Default for RateTable {
    fn default() -> Self {
        Self::new()
    }
}

impl RateTable {
    #[must_use]
    pub fn new() -> Self {
        Self {
            shards: (0..SHARDS).map(|_| Mutex::default()).collect(),
            hasher: RandomState::new(),
        }
    }

    /// The number of keys in the table.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shards
            .iter()
            .map(|shard| lock(shard).entries.len())
            .sum()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn shard_of(&self, key: &RateKey) -> usize {
        // The remainder is below 64, so the fallback is never used.
        usize::try_from(self.hasher.hash_one(key) % SHARDS as u64).unwrap_or_default()
    }
}

/// A panic elsewhere cannot leave a part of the table half changed in a way that matters.
fn lock(shard: &Mutex<Shard>) -> MutexGuard<'_, Shard> {
    shard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RateLimitStore for RateTable {
    fn check(&self, keys: &[(RateKey, Quota)], now: Timestamp) -> Decision {
        let now = now.as_offset().unix_timestamp_nanos();
        // All parts are locked in the order of their numbers, each one once. So two requests
        // with the same keys in another order never wait for each other.
        let shards: Vec<usize> = keys.iter().map(|(key, _)| self.shard_of(key)).collect();
        let mut numbers = shards.clone();
        numbers.sort_unstable();
        numbers.dedup();
        let mut locked: Vec<MutexGuard<'_, Shard>> = numbers
            .iter()
            .map(|number| lock(&self.shards[*number]))
            .collect();

        // First the check of all keys, then the charge: a refused request costs nothing.
        let mut longest_wait = 0;
        let mut charges = Vec::with_capacity(keys.len());
        for ((key, quota), shard) in keys.iter().zip(shards) {
            let place = numbers.partition_point(|number| *number < shard);
            let arrival = locked[place].arrival(key).unwrap_or(now).max(now);
            longest_wait = longest_wait.max(arrival - quota.tolerance - now);
            charges.push((place, *key, arrival + quota.interval));
        }
        if longest_wait > 0 {
            let seconds = (longest_wait + NANOS_PER_SECOND - 1) / NANOS_PER_SECOND;
            return Decision::Refused {
                retry_after_secs: u64::try_from(seconds).unwrap_or(u64::MAX),
            };
        }
        for (place, key, arrival) in charges {
            locked[place].set_arrival(key, arrival);
        }
        Decision::Allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::time::Instant;

    fn at(secs: u64) -> Timestamp {
        Timestamp::from_offset(time::OffsetDateTime::UNIX_EPOCH).add(Duration::from_secs(secs))
    }

    fn number(n: u32) -> RateKey {
        RateKey::address(RateClass::Read, IpAddr::V4(Ipv4Addr::from(n)))
    }

    #[test]
    fn expired_key_equals_missing_key() {
        let quota = Quota::new(1, Duration::from_secs(10), 3);
        let table = RateTable::new();
        assert!(table.is_empty());
        for _ in 0..3 {
            assert_eq!(table.check(&[(number(1), quota)], at(0)), Decision::Allowed);
        }
        assert!(!table.is_empty());
        // At 30 s the TAT of the first key has just passed: both keys have three requests.
        for key in [number(1), number(2)] {
            for _ in 0..3 {
                assert_eq!(table.check(&[(key, quota)], at(30)), Decision::Allowed);
            }
            assert_eq!(
                table.check(&[(key, quota)], at(30)),
                Decision::Refused {
                    retry_after_secs: 10
                }
            );
        }
    }

    #[test]
    fn refused_request_charges_nothing() {
        let table = RateTable::new();
        let small = (number(1), Quota::new(1, Duration::from_secs(60), 1));
        let large = (number(2), Quota::new(1, Duration::from_secs(60), 2));
        assert_eq!(table.check(&[small, large], at(0)), Decision::Allowed);
        for _ in 0..5 {
            assert_ne!(table.check(&[small, large], at(0)), Decision::Allowed);
        }
        assert_eq!(table.check(&[large], at(0)), Decision::Allowed);
        assert_ne!(table.check(&[large], at(0)), Decision::Allowed);
    }

    /// Removal keeps the list and the index together, also for the entry that moves.
    #[test]
    fn a_full_part_stays_consistent() {
        let mut shard = Shard::default();
        let size = u32::try_from(KEYS_PER_SHARD).unwrap();
        for n in 0..3 * size {
            shard.set_arrival(number(n), i128::from(n));
            assert_eq!(shard.arrival(&number(n)), Some(i128::from(n)));
        }
        assert_eq!(shard.entries.len(), KEYS_PER_SHARD);
        assert_eq!(shard.places.len(), KEYS_PER_SHARD);
        for (place, (key, arrival)) in shard.entries.iter().enumerate() {
            assert_eq!(shard.places.get(key), Some(&place));
            assert_eq!(shard.arrival(key), Some(*arrival));
        }
        // The oldest go first: hardly any of the first third is left. If each removal
        // were random, about 1,562 / e^2 = 211 of them would be.
        let old = shard.entries.iter().filter(|(_, a)| *a < i128::from(size));
        let old = old.count();
        assert!(old < 60, "{old} of the oldest are left");
    }

    #[test]
    fn at_most_100_000_keys() {
        const { assert!(SHARDS * KEYS_PER_SHARD <= 100_000) };
        let table = RateTable::new();
        assert_eq!(table.shards.len(), 64);
        // Every part is used.
        let quota = Quota::new(1, Duration::from_secs(60), 1);
        for n in 0..2_000 {
            assert_eq!(table.check(&[(number(n), quota)], at(0)), Decision::Allowed);
        }
        assert!(table.shards.iter().all(|s| !lock(s).entries.is_empty()));
        assert_eq!(table.len(), 2_000);
    }

    #[test]
    fn a_burst_of_0_is_a_burst_of_1() {
        let time = Duration::from_secs(1);
        assert_eq!(Quota::new(1, time, 0), Quota::new(1, time, 1));
        assert_ne!(Quota::new(1, time, 1), Quota::new(1, time, 2));
    }

    #[test]
    fn a_prefix_is_64_bits() {
        let key = |ip: [u16; 8]| RateKey::address(RateClass::Read, Ipv6Addr::from(ip).into());
        assert_eq!(
            key([1, 2, 3, 4, 5, 6, 7, 8]),
            key([1, 2, 3, 4, 9, 9, 9, 9])
        );
        for other in [[9, 2, 3, 4], [1, 9, 3, 4], [1, 2, 9, 4], [1, 2, 3, 9]] {
            let [a, b, c, d] = other;
            assert_ne!(key([1, 2, 3, 4, 5, 6, 7, 8]), key([a, b, c, d, 5, 6, 7, 8]));
        }
    }

    /// Half of the checks of a full table, with address and account, take less than 2 µs.
    /// Without optimisation the same work may take 20 times as long.
    #[test]
    fn median_cost() {
        let limit = Duration::from_micros(if cfg!(debug_assertions) { 40 } else { 2 });
        let table = RateTable::new();
        let quotas = RateClass::Read.quotas();
        for n in 0..100_000 {
            let _ = table.check(&[(number(n), quotas.address)], at(0));
        }
        let mut times: Vec<Duration> = (0..10_001_u32)
            .map(|n| {
                let user = RateKey::account(RateClass::Read, UserId::new());
                let keys = [(number(n * 7), quotas.address), (user, quotas.account)];
                let start = Instant::now();
                let _ = std::hint::black_box(table.check(&keys, at(1)));
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        let median = times[times.len() / 2];
        println!("median cost of a check: {median:?}");
        assert!(median < limit, "{median:?}");
    }
}
