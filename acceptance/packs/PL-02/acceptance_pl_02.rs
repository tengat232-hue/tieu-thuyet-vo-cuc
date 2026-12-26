//! Acceptance tests for PL-02, part `platform`: rate limits, cache, one effect per event
//! and per request.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/PL-02/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/pl02_db.rs"]
mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kernel::{AppError, Timestamp, UserId};
use support::{ProductionDb, effect};
use uuid::Uuid;

/// No wait in this file may last longer.
const PATIENCE: Duration = Duration::from_secs(20);

async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, future)
        .await
        .unwrap_or_else(|_| panic!("{what}: no end after {PATIENCE:?}"))
}

mod ratelimit {
    use std::net::{IpAddr, Ipv4Addr};

    use platform::rate_limit::{Decision, Quota, RateClass, RateKey, RateLimitStore, RateTable};
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    use super::*;

    const SECOND: i64 = 1_000_000; // times in this module are whole microseconds

    fn at(micros: i64) -> Timestamp {
        let start: Timestamp = serde_json::from_str("\"2027-01-15T10:00:00Z\"").unwrap();
        start.add(Duration::from_micros(u64::try_from(micros).unwrap()))
    }

    fn address(text: &str) -> RateKey {
        RateKey::address(RateClass::Read, text.parse::<IpAddr>().unwrap())
    }

    fn allowed(table: &RateTable, keys: &[(RateKey, Quota)], now: Timestamp) -> bool {
        table.check(keys, now) == Decision::Allowed
    }

    /// A token bucket in whole numbers: one token is worth `interval` microseconds.
    struct Bucket {
        interval: i64,
        burst: i64,
        level: i64,
        last: i64,
    }

    impl Bucket {
        fn new(interval: i64, burst: i64) -> Self {
            Self {
                interval,
                burst,
                level: interval * burst,
                last: 0,
            }
        }

        fn refill(&mut self, now: i64) {
            self.level = (self.level + now - self.last).min(self.interval * self.burst);
            self.last = now;
        }

        /// Microseconds until the next request passes.
        fn missing(&self) -> i64 {
            (self.interval - self.level).max(0)
        }

        fn take(&mut self, now: i64) -> Decision {
            self.refill(now);
            let missing = self.missing();
            if missing == 0 {
                self.level -= self.interval;
                return Decision::Allowed;
            }
            Decision::Refused {
                retry_after_secs: u64::try_from((missing + SECOND - 1) / SECOND).unwrap(),
            }
        }
    }

    fn vectors() {
        let file = support::repo_root().join("testdata/vectors/math.release1.json");
        let all: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(file).expect("the vectors")).unwrap();
        let cases = all["gcra"].as_array().expect("vectors `gcra`");
        assert!(cases.len() >= 3);
        for (number, case) in cases.iter().enumerate() {
            let table = RateTable::new();
            let rate = u32::try_from(case["rate_per_s"].as_u64().unwrap()).unwrap();
            let burst = u32::try_from(case["burst"].as_u64().unwrap()).unwrap();
            let quota = Quota::new(rate, Duration::from_secs(1), burst);
            let got: Vec<bool> = case["arrivals_s"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| (t.as_f64().unwrap() * SECOND as f64) as i64)
                .map(|t| allowed(&table, &[(address("192.0.2.1"), quota)], at(t)))
                .collect();
            let expected: Vec<bool> =
                serde_json::from_value(case["expected_accept"].clone()).unwrap();
            assert_eq!(got, expected, "vector gcra #{number}");
        }
    }

    fn random_rows() {
        let seed: u64 = rand::random();
        println!("seed {seed}");
        let mut rng = StdRng::seed_from_u64(seed);
        let table = RateTable::new();
        for row in 0..1_000 {
            // From 100 a second to one in 10 s; written as `count` in `count` intervals.
            let interval = 10_i64.pow(rng.gen_range(4..7)) * rng.gen_range(1..=10);
            let burst = rng.gen_range(1..=50_i64);
            let count = rng.gen_range(1..=20_u32);
            let per = Duration::from_micros(u64::try_from(interval).unwrap()) * count;
            let quota = Quota::new(count, per, u32::try_from(burst).unwrap());
            let key = RateKey::account(RateClass::Write, UserId::new());
            let mut bucket = Bucket::new(interval, burst);
            let mut now = 0;
            for arrival in 0..120 {
                bucket.refill(now);
                now += match rng.gen_range(0..8) {
                    0..=3 => 0,
                    4 => rng.gen_range(0..=interval),
                    5 => rng.gen_range(0..=3 * interval * burst),
                    // Exactly the moment when the next one passes, and just before.
                    6 => bucket.missing(),
                    _ => (bucket.missing() - 1).max(0),
                };
                assert_eq!(
                    table.check(&[(key, quota)], at(now)),
                    bucket.take(now),
                    "seed {seed}, row {row}, arrival {arrival}: one in {interval} µs, burst {burst}, at {now} µs"
                );
            }
        }
    }

    /// The number of `Retry-After` is right: then it passes, one second earlier it does not.
    fn retry_after() {
        for (interval_ms, burst) in [(250, 1), (1_000, 3), (1_500, 1), (12_000, 5), (864_000, 2)] {
            let quota = Quota::new(1, Duration::from_millis(interval_ms), burst);
            let key = address("192.0.2.2");
            let full = || {
                let table = RateTable::new();
                for _ in 0..burst {
                    assert!(allowed(&table, &[(key, quota)], at(0)));
                }
                table
            };
            let Decision::Refused { retry_after_secs } = full().check(&[(key, quota)], at(0))
            else {
                panic!("past the burst");
            };
            let secs = i64::try_from(retry_after_secs).unwrap();
            assert!(secs >= 1);
            assert!(allowed(&full(), &[(key, quota)], at(secs * SECOND)));
            assert!(!allowed(&full(), &[(key, quota)], at((secs - 1) * SECOND)));
        }
    }

    fn two_keys() {
        let quota = |burst| Quota::new(1, Duration::from_secs(60), burst);
        for swapped in [false, true] {
            // Either the account or the address is used up first.
            for (address_burst, account_burst) in [(5, 3), (3, 5)] {
                let table = RateTable::new();
                let ip = (address("192.0.2.3"), quota(address_burst));
                let user = (
                    RateKey::account(RateClass::Read, UserId::new()),
                    quota(account_burst),
                );
                let both = if swapped { [user, ip] } else { [ip, user] };
                for _ in 0..3 {
                    assert!(allowed(&table, &both, at(0)));
                }
                for _ in 0..10 {
                    assert_eq!(
                        table.check(&both, at(0)),
                        Decision::Refused {
                            retry_after_secs: 60
                        }
                    );
                }
                // The refused ones cost nothing: the other key still has exactly 2.
                let (other, full) = if address_burst == 5 {
                    (ip, user)
                } else {
                    (user, ip)
                };
                let left = (0..5).filter(|_| allowed(&table, &[other], at(0))).count();
                assert_eq!(left, 2, "a refused request charged the other key");
                // And nothing on the full key: after one interval it has exactly 1.
                let again = (0..5)
                    .filter(|_| allowed(&table, &[full], at(60 * SECOND)))
                    .count();
                assert_eq!(again, 1, "a refused request charged the full key");
            }
        }
        // Both full: the longer wait counts.
        let table = RateTable::new();
        let slow = (
            RateKey::account(RateClass::Read, UserId::new()),
            Quota::new(1, Duration::from_secs(90), 1),
        );
        for both in [
            [(address("192.0.2.4"), quota(1)), slow],
            [slow, (address("192.0.2.4"), quota(1))],
        ] {
            let _ = table.check(&both, at(0));
            assert_eq!(
                table.check(&both, at(0)),
                Decision::Refused {
                    retry_after_secs: 90
                }
            );
        }
    }

    /// 8 threads at once: exactly the burst passes, and two keys never lock each other out.
    fn parallel() {
        for round in 0..50 {
            let table = RateTable::new();
            let quota = Quota::new(1, Duration::from_secs(60), 20);
            let ip = (address("192.0.2.5"), quota);
            let user = (RateKey::account(RateClass::Read, UserId::new()), quota);
            let start = std::sync::Barrier::new(8);
            let passed: usize = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..8)
                    .map(|n| {
                        let (table, start) = (&table, &start);
                        scope.spawn(move || {
                            let keys = if n % 2 == 0 { [ip, user] } else { [user, ip] };
                            start.wait();
                            (0..10).filter(|_| allowed(table, &keys, at(0))).count()
                        })
                    })
                    .collect();
                threads.into_iter().map(|t| t.join().unwrap()).sum()
            });
            assert_eq!(passed, 20, "round {round}");
        }
    }

    #[test]
    fn gcra_equals_token_bucket() {
        vectors();
        random_rows();
        retry_after();
        two_keys();
        parallel();
        // Without a key nothing is limited.
        assert_eq!(RateTable::new().check(&[], at(0)), Decision::Allowed);
    }

    /// Which addresses share one entry.
    fn prefixes() {
        let once = Quota::new(1, Duration::from_secs(60), 1);
        for (first, second, same) in [
            ("2001:db8:1:2::1", "2001:db8:1:2:ffff:ffff:ffff:ffff", true),
            ("2001:db8:1:2::1", "2001:db8:1:3::1", false),
            ("2001:db8:1:2::1", "2001:db9:1:2::1", false),
            ("192.0.2.7", "192.0.2.7", true),
            ("192.0.2.7", "192.0.2.8", false),
            // The same IPv4 address, written as IPv6. Not all of them are one /64.
            ("192.0.2.7", "::ffff:192.0.2.7", true),
            ("::ffff:192.0.2.7", "::ffff:192.0.2.8", false),
        ] {
            let table = RateTable::new();
            assert_eq!(table.len(), 0);
            assert!(allowed(&table, &[(address(first), once)], at(0)));
            assert_eq!(table.len(), 1);
            assert_eq!(
                allowed(&table, &[(address(second), once)], at(0)),
                !same,
                "{first} and {second}"
            );
            assert_eq!(table.len(), if same { 1 } else { 2 }, "{first}, {second}");
        }
        // One class does not use up another one.
        let table = RateTable::new();
        let ip: IpAddr = "192.0.2.9".parse().unwrap();
        let user = UserId::new();
        for class in [RateClass::Read, RateClass::Write] {
            for key in [RateKey::address(class, ip), RateKey::account(class, user)] {
                assert!(allowed(&table, &[(key, once)], at(0)), "{class:?}");
                assert!(!allowed(&table, &[(key, once)], at(0)), "{class:?}");
            }
        }
    }

    #[test]
    fn memory_bounded() {
        const INVENTED: u32 = 1_000_000;
        const LIMIT: usize = 100_000;
        prefixes();

        // Within 0.2 s: 1,000,000 addresses send one request each. An entry lives for 0.1 s
        // after one request, so the table is full of live ones. At the same time a normal
        // reader sends 100 requests, and a greedy one 1,200.
        let table = RateTable::new();
        let quota = Quota::new(600, Duration::from_secs(60), 300);
        let reader = [(address("198.51.100.1"), quota)];
        let greedy = [(address("198.51.100.2"), quota)];
        let mut bucket = Bucket::new(SECOND / 10, 300);
        // The greedy one has used up everything before the flood begins.
        for _ in 0..400 {
            assert_eq!(table.check(&greedy, at(0)), bucket.take(0));
        }
        let mut most = 0;
        for n in 0..INVENTED {
            let now = i64::from(n) / 5;
            if n % 10_000 == 0 {
                assert!(allowed(&table, &reader, at(now)), "the normal reader, {n}");
            }
            if n % 833 == 0 {
                assert_eq!(
                    table.check(&greedy, at(now)),
                    bucket.take(now),
                    "whoever is at the limit must not be forgotten, {n}"
                );
            }
            let invented = RateKey::address(
                RateClass::Read,
                IpAddr::V4(Ipv4Addr::from(0x0100_0000_u32 + n)),
            );
            assert!(
                allowed(&table, &[(invented, quota)], at(now)),
                "a new address is refused because the table is full, {n}"
            );
            if n % 1_000 == 0 {
                most = most.max(table.len());
            }
        }
        most = most.max(table.len());
        assert!(most <= LIMIT, "{most} entries");
        assert!(
            most > LIMIT / 2,
            "only {most} entries: the test proves nothing"
        );
        for second in 1..70 {
            assert!(allowed(&table, &reader, at(second * SECOND)), "afterwards");
        }
    }
}

mod cache {
    use std::pin::pin;

    use futures::poll;
    use platform::testing::TestDb;
    use tokio::sync::{Notify, watch};

    use super::*;

    const TTL: Duration = Duration::from_secs(30);

    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    struct Row {
        text: String,
    }

    async fn read(db: &platform::Db) -> Result<Row, AppError> {
        let text = sqlx::query_scalar("select text from public.acc_row")
            .fetch_one(db.pool())
            .await
            .map_err(|e| AppError::internal(e.into()))?;
        Ok(Row { text })
    }

    async fn write(db: &platform::Db, text: &str) {
        sqlx::query("update public.acc_row set text = $1")
            .bind(text)
            .execute(db.pool())
            .await
            .unwrap();
    }

    /// The plain use: read from the database, without a barrier.
    async fn get(db: &platform::Db, key: &str) -> String {
        let row = platform::cache().get_or_load(key, TTL, || read(db)).await;
        row.expect("the row").text.clone()
    }

    fn new_key() -> String {
        format!("vc:acc:row:{}", Uuid::now_v7())
    }

    async fn late_loader(db: &platform::Db) {
        write(db, "old").await;
        let key = new_key();
        let entered = Arc::new(Notify::new());
        let (open, gate) = watch::channel(false);
        // Loader A reads the old row and stops.
        let a = tokio::spawn({
            let (db, key, entered) = (db.clone(), key.clone(), entered.clone());
            async move {
                let row = platform::cache()
                    .get_or_load(&key, TTL, || {
                        let (db, entered, mut gate) = (db.clone(), entered.clone(), gate.clone());
                        async move {
                            let row = read(&db).await?;
                            entered.notify_one();
                            gate.wait_for(|open| *open).await.expect("the gate");
                            Ok(row)
                        }
                    })
                    .await;
                row.expect("the row").text.clone()
            }
        });
        soon("loader A starts", entered.notified()).await;

        write(db, "new").await;
        platform::cache().invalidate(&key);

        // B comes after the removal, while A is still on its way.
        let mut b = pin!(get(db, &key));
        let early = poll!(b.as_mut());
        open.send(true).unwrap();
        let b = match early {
            std::task::Poll::Ready(text) => text,
            std::task::Poll::Pending => soon("B", b).await,
        };
        assert_eq!(b, "new", "joined a load from before the change");
        let a = soon("A", a).await.unwrap();
        assert_eq!(a, "new", "A gets its answer after the removal");
        assert_eq!(get(db, &key).await, "new", "A has stored what it read");
    }

    /// Somebody reads between the two steps of the writer. That is harmless only in the
    /// order "commit, then invalidate".
    async fn order_of_the_writer(db: &platform::Db) {
        write(db, "old").await;
        let key = new_key();
        assert_eq!(get(db, &key).await, "old");
        write(db, "unseen").await;
        assert_eq!(get(db, &key).await, "old", "it is a cache");
        write(db, "new").await;
        get(db, &key).await;
        platform::cache().invalidate(&key);
        assert_eq!(get(db, &key).await, "new");
        // Another key is not touched by a removal.
        let other = new_key();
        assert_eq!(get(db, &other).await, "new");
        write(db, "newer").await;
        platform::cache().invalidate(&key);
        assert_eq!(get(db, &other).await, "new");
        assert_eq!(get(db, &key).await, "newer");
    }

    async fn one_load_for_100() {
        let loads = Arc::new(AtomicUsize::new(0));
        let (open, gate) = watch::channel(false);
        let key = new_key();
        let mut callers: Vec<_> = (0..100)
            .map(|_| {
                Box::pin(platform::cache().get_or_load(&key, TTL, || {
                    let (loads, mut gate) = (loads.clone(), gate.clone());
                    async move {
                        let number = loads.fetch_add(1, Ordering::SeqCst);
                        gate.wait_for(|open| *open).await.expect("the gate");
                        Ok(Row {
                            text: number.to_string(),
                        })
                    }
                }))
            })
            .collect();
        for caller in &mut callers {
            assert!(poll!(caller.as_mut()).is_pending());
        }
        open.send(true).unwrap();
        for row in soon("100 callers", futures::future::join_all(callers)).await {
            assert_eq!(row.expect("the row").text, "0");
        }
        assert_eq!(loads.load(Ordering::SeqCst), 1);

        // The same with real threads.
        for round in 0..50 {
            let loads = Arc::new(AtomicUsize::new(0));
            let key = new_key();
            let start = Arc::new(tokio::sync::Barrier::new(100));
            let callers: Vec<_> = (0..100)
                .map(|_| {
                    let (loads, key, start) = (loads.clone(), key.clone(), start.clone());
                    tokio::spawn(async move {
                        start.wait().await;
                        let load = || async {
                            loads.fetch_add(1, Ordering::SeqCst);
                            tokio::task::yield_now().await;
                            Ok(7_u32)
                        };
                        *platform::cache()
                            .get_or_load(&key, TTL, load)
                            .await
                            .unwrap()
                    })
                })
                .collect();
            for caller in callers {
                assert_eq!(soon("a caller", caller).await.unwrap(), 7);
            }
            assert_eq!(loads.load(Ordering::SeqCst), 1, "round {round}");
        }
    }

    async fn failure_is_not_kept() {
        let key = new_key();
        let tries = AtomicUsize::new(0);
        let load = || async {
            match tries.fetch_add(1, Ordering::SeqCst) {
                0 => Err(AppError::not_found("acc.not_there")),
                n => Ok(n),
            }
        };
        let first = platform::cache().get_or_load(&key, TTL, load).await;
        assert_eq!(first.expect_err("it failed").code, "acc.not_there");
        for _ in 0..3 {
            let next = platform::cache().get_or_load(&key, TTL, load).await;
            assert_eq!(*next.expect("a second try"), 1);
        }
        assert_eq!(tries.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn late_loader_cannot_resurrect() {
        let t = TestDb::new().await;
        sqlx::raw_sql(
            "create table public.acc_row (text text not null);
             insert into public.acc_row values ('')",
        )
        .execute(t.db.pool())
        .await
        .unwrap();
        for _ in 0..20 {
            late_loader(&t.db).await;
        }
        order_of_the_writer(&t.db).await;
        one_load_for_100().await;
        failure_is_not_kept().await;
        assert!(
            std::ptr::eq(platform::cache(), platform::cache()),
            "one cache"
        );
    }
}

mod once {
    use platform::once::once;

    use super::*;

    /// A handler that adds 1, as every handler of an event does.
    async fn handle(db: &platform::Db, handler: &'static str, event: Uuid) -> bool {
        platform::with_tx(db, |conn| {
            Box::pin(async move {
                let first = once(conn, handler, event).await?;
                if first {
                    effect(conn, handler, event).await;
                }
                Ok(first)
            })
        })
        .await
        .expect("a repeated event is no error")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn repeat_has_no_effect() {
        let t = ProductionDb::new().await;
        let (a, b) = ("acc.first", "acc.second");

        // One after the other.
        let event = Uuid::now_v7();
        for n in 0..10 {
            assert_eq!(handle(&t.db, a, event).await, n == 0, "call {n}");
        }
        assert_eq!(t.effects(a, event).await, 1);
        // Another handler of the same event has its own effect, and so has another event.
        assert!(handle(&t.db, b, event).await);
        assert!(!handle(&t.db, b, event).await);
        assert_eq!(t.effects(b, event).await, 1);
        assert_eq!(t.effects(a, event).await, 1);
        assert!(handle(&t.db, a, Uuid::now_v7()).await);

        // 20 at once.
        for round in 0..50 {
            let event = Uuid::now_v7();
            let start = Arc::new(tokio::sync::Barrier::new(20));
            let calls: Vec<_> = (0..20)
                .map(|_| {
                    let (db, start) = (t.db.clone(), start.clone());
                    tokio::spawn(async move {
                        start.wait().await;
                        handle(&db, "acc.first", event).await
                    })
                })
                .collect();
            let mut first = 0;
            for call in calls {
                first += usize::from(soon("a call", call).await.unwrap());
            }
            assert_eq!(first, 1, "round {round}");
            assert_eq!(t.effects(a, event).await, 1, "round {round}");
        }

        // A try that rolls back leaves nothing behind.
        let event = Uuid::now_v7();
        let failed: Result<(), AppError> = platform::with_tx(&t.db, |conn| {
            Box::pin(async move {
                assert!(once(conn, "acc.first", event).await?);
                effect(conn, "acc.first", event).await;
                Err(AppError::conflict("acc.broken"))
            })
        })
        .await;
        assert_eq!(failed.unwrap_err().code, "acc.broken");
        assert_eq!(t.effects(a, event).await, 0);
        assert!(handle(&t.db, a, event).await, "the next try is the first");
        assert_eq!(t.effects(a, event).await, 1);
        t.remove().await;
    }
}

mod idempotency {
    use std::collections::BTreeMap;

    use platform::idempotency::idempotent;
    use tokio::sync::{Notify, watch};
    use tokio::task::JoinHandle;

    use super::*;

    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
    struct Answer {
        id: Uuid,
        title: String,
        ratio: f64,
        note: Option<String>,
    }

    fn bytes(answer: &Answer) -> Vec<u8> {
        serde_json::to_vec(answer).unwrap()
    }

    /// What the use case does at the end.
    #[derive(Clone, Copy)]
    enum End {
        Answer,
        Invalid,
        Broken,
    }

    /// A use case that creates something with a new id. `what` counts its effects.
    async fn create(
        db: &platform::Db,
        user: UserId,
        key: Option<&str>,
        body: &str,
        what: Uuid,
        end: End,
    ) -> Result<Answer, AppError> {
        idempotent(db, user, key, body.as_bytes(), |conn| {
            Box::pin(async move {
                effect(conn, "create", what).await;
                finish(end)
            })
        })
        .await
    }

    fn finish(end: End) -> Result<Answer, AppError> {
        match end {
            End::Answer => Ok(Answer {
                id: Uuid::now_v7(),
                title: "Kiếm Tôn Vô Cực ✨ <script>\"\\\n".to_owned(),
                ratio: 4.5,
                note: None,
            }),
            End::Invalid => Err(AppError::invalid(
                "acc.invalid",
                BTreeMap::from([("title".to_owned(), "too_short")]),
            )),
            End::Broken => Err(AppError::internal(anyhow::anyhow!("acc: broken"))),
        }
    }

    /// Like `create`, but stops before its end until the gate opens.
    fn held(
        t: &ProductionDb,
        user: UserId,
        what: Uuid,
        end: End,
        gate: &watch::Receiver<bool>,
    ) -> (JoinHandle<Result<Answer, AppError>>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let (db, mut gate, signal) = (t.db.clone(), gate.clone(), entered.clone());
        let task = tokio::spawn(async move {
            idempotent(&db, user, Some("held"), b"{}", |conn| {
                Box::pin(async move {
                    effect(conn, "create", what).await;
                    signal.notify_one();
                    gate.wait_for(|open| *open).await.expect("the gate");
                    finish(end)
                })
            })
            .await
        });
        (task, entered)
    }

    /// The second request arrives while the first one is still open.
    async fn twin_of_a_held_one(t: &ProductionDb, end: End) {
        let (user, what) = (UserId::new(), Uuid::now_v7());
        let (open, gate) = watch::channel(false);
        let (first, entered) = held(t, user, what, end, &gate);
        soon("the first request runs", entered.notified()).await;
        let second = tokio::spawn({
            let db = t.db.clone();
            async move { create(&db, user, Some("held"), "{}", what, End::Answer).await }
        });
        t.until_waiting(1).await;
        assert!(!second.is_finished());
        open.send(true).unwrap();
        let first = soon("the first", first).await.unwrap();
        let second = soon("the second", second).await.unwrap();
        let second = second.expect("the second gets an answer");
        assert_eq!(t.effects("create", what).await, 1);
        match end {
            End::Answer => assert_eq!(bytes(&first.unwrap()), bytes(&second)),
            End::Invalid | End::Broken => assert!(first.is_err(), "the second one ran"),
        }
    }

    async fn many_twins(t: &ProductionDb) {
        for round in 0..50 {
            let (user, what) = (UserId::new(), Uuid::now_v7());
            let start = Arc::new(tokio::sync::Barrier::new(10));
            let calls: Vec<_> = (0..10)
                .map(|_| {
                    let (db, start) = (t.db.clone(), start.clone());
                    tokio::spawn(async move {
                        start.wait().await;
                        create(&db, user, Some("twins"), "{}", what, End::Answer).await
                    })
                })
                .collect();
            let mut answers = Vec::new();
            for call in calls {
                answers.push(bytes(&soon("a twin", call).await.unwrap().expect("a twin")));
            }
            answers.dedup();
            assert_eq!(answers.len(), 1, "round {round}: one answer for all");
            assert_eq!(t.effects("create", what).await, 1, "round {round}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_twins_one_effect() {
        let t = ProductionDb::new().await;
        for end in [End::Answer, End::Broken, End::Invalid] {
            for _ in 0..10 {
                twin_of_a_held_one(&t, end).await;
            }
        }
        many_twins(&t).await;

        // Later repeats, and another body with the same key.
        let (user, what) = (UserId::new(), Uuid::now_v7());
        let call = |user, key, body, end| create(&t.db, user, key, body, what, end);
        let ok = End::Answer;
        let first = bytes(&call(user, Some("k"), "{\"a\":1}", ok).await.unwrap());
        for _ in 0..3 {
            let again = call(user, Some("k"), "{\"a\":1}", ok).await.unwrap();
            assert_eq!(bytes(&again), first);
            let other = call(user, Some("k"), "{\"a\":2}", ok).await.unwrap_err();
            assert_eq!(
                (other.status, other.code),
                (422, "request.idempotency_mismatch")
            );
        }
        assert_eq!(t.effects("create", what).await, 1);
        // The key of another user, and another key, are independent.
        for (user, key) in [(UserId::new(), "k"), (user, "K")] {
            let other = call(user, Some(key), "{\"a\":1}", ok).await.unwrap();
            assert_ne!(bytes(&other), first);
        }
        assert_eq!(t.effects("create", what).await, 3);

        // An error is not stored: it changes nothing, and the key is free, also for a
        // corrected body.
        for (end, status, code, next) in [
            (End::Invalid, 422, "acc.invalid", "{\"title\":\"dài hơn\"}"),
            (End::Broken, 500, "internal.error", "{}"),
        ] {
            let (user, what) = (UserId::new(), Uuid::now_v7());
            for _ in 0..2 {
                let error = create(&t.db, user, Some("k"), "{}", what, end).await;
                let error = error.unwrap_err();
                assert_eq!((error.status, error.code), (status, code));
                assert_eq!(error.fields.is_some(), status == 422);
                assert_eq!(t.effects("create", what).await, 0);
            }
            create(&t.db, user, Some("k"), next, what, ok)
                .await
                .expect("the key is free after an error");
            assert_eq!(t.effects("create", what).await, 1);
        }

        // A request that is given up (the browser has gone) frees its key as well.
        let (user, what) = (UserId::new(), Uuid::now_v7());
        let (_open, gate) = watch::channel(false);
        let (gone, entered) = held(&t, user, what, ok, &gate);
        soon("the request runs", entered.notified()).await;
        gone.abort();
        assert!(soon("the end", gone).await.unwrap_err().is_cancelled());
        soon(
            "the next request",
            create(&t.db, user, Some("held"), "{}", what, ok),
        )
        .await
        .expect("the key is free");
        assert_eq!(t.effects("create", what).await, 1);

        // Which keys are keys.
        let (user, what) = (UserId::new(), Uuid::now_v7());
        let longest = "aZ09_-".repeat(11)[..64].to_owned();
        create(&t.db, user, Some(&longest), "{}", what, ok)
            .await
            .expect("64 characters");
        assert_eq!(t.effects("create", what).await, 1);
        for bad in [&format!("{longest}a"), "", "a b", "a/b", "khoá", "a\n"] {
            let error = create(&t.db, user, Some(bad), "{}", what, ok).await;
            let error = error.expect_err("no key");
            assert_eq!(
                (error.status, error.code),
                (422, "request.idempotency_key_invalid"),
                "{bad:?}"
            );
        }
        assert_eq!(t.effects("create", what).await, 1);

        // Without a key it runs each time, in one transaction as well.
        for n in 2..4 {
            create(&t.db, user, None, "{}", what, ok).await.unwrap();
            assert_eq!(t.effects("create", what).await, n);
        }
        let error = create(&t.db, user, None, "{}", what, End::Invalid).await;
        assert_eq!(error.unwrap_err().code, "acc.invalid");
        assert_eq!(t.effects("create", what).await, 3);
        t.remove().await;
    }
}
