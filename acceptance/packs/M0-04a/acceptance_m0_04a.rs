//! Acceptance tests for M0-04a (migrations give way to readers).
//! Written before the implementation (ADR-048); PROTECTED: the coder must not change them.
//! CI installs this file from `acceptance/packs/M0-04a/`.
//!
//! The small migrations run as a role that is no superuser, in a database of their own.
//! What a refused attempt did is counted in sequences, because a rollback keeps those.
#![allow(clippy::pedantic)]

#[path = "support/m004a_support.rs"]
mod support;

use std::time::{Duration, Instant};

use platform::testing::MigrateLimits;
use support::{Site, plan, quick, refusals, run};

const CHANGE: &str = "AccessExclusiveLock";
const VACUUM: &str = "ShareUpdateExclusiveLock";

mod deploy {
    use super::*;
    use support::{BEFORE_RELEASE_1, chain, real_plan, until_refused};

    /// The check that is easiest to lose: `vocuc migrate` itself, with the real migrations,
    /// while somebody reads every table.
    #[tokio::test]
    async fn the_real_command_gives_way_and_repeats() {
        let site = Site::stopped_at(BEFORE_RELEASE_1).await;
        let mut reader = site.root().await;
        run(
            &mut reader,
            "begin;
             do $$ declare t regclass; begin
                 for t in select c.oid from pg_class c
                     where c.relkind in ('r', 'p') and c.relname <> '_sqlx_migrations'
                         and c.relnamespace::regnamespace::text
                             not in ('pg_catalog', 'information_schema', 'pg_toast')
                 loop
                     execute format('lock table %s in access share mode', t);
                 end loop;
             end $$",
        )
        .await;

        let url = site.url();
        let migrate = async {
            match platform::migrate(&url).await {
                Ok(report) => report.applied,
                Err(e) => panic!("the migrations must run: {}", chain(e)),
            }
        };
        let release = async {
            until_refused(2).await;
            run(&mut reader, "rollback").await;
        };
        let limit = Duration::from_secs(90);
        let both = async { tokio::join!(migrate, release) };
        let (applied, ()) = tokio::time::timeout(limit, both).await.expect("no end");

        let all = real_plan().await;
        let new: Vec<i64> = all
            .iter()
            .map(|m| m.version)
            .filter(|v| *v > BEFORE_RELEASE_1)
            .collect();
        assert!(!new.is_empty());
        assert_eq!(applied, new);
        for (attempt, refused) in (1..=2).zip(refusals()) {
            assert_eq!(refused.version, Some(new[0]), "{refused:?}");
            assert_eq!(refused.attempt, attempt, "{refused:?}");
            assert_eq!(refused.sqlstate, "55P03", "{refused:?}");
            assert_eq!(refused.limit_ms, 60_000, "{refused:?}");
            assert!((300..=700).contains(&refused.pause_ms), "{refused:?}");
        }
        let again = platform::migrate(&url).await.expect("a second run");
        assert_eq!(again.applied, Vec::<i64>::new());
    }

    #[test]
    fn the_real_limits() {
        let real = MigrateLimits::default();
        assert_eq!(real.lock_timeout, Duration::from_millis(200));
        assert_eq!(*real.pause.start(), Duration::from_millis(300));
        assert_eq!(*real.pause.end(), Duration::from_millis(700));
        assert_eq!(real.give_up_after, Duration::from_secs(60));
        assert_eq!(real.vacuum_lock_timeout, Duration::from_millis(1500));
    }
}

mod collision {
    use super::*;
    use std::cell::Cell;
    use support::{holds, number, succeed, tick, tries, until, waits};

    const THREE_TABLES: &str = "select nextval('tries_1');
        alter table one add column extra int;
        alter table two add column extra int;
        alter table three add column extra int;";

    /// The reader holds `three`, the migration holds `one` and wants `three`, and now the
    /// reader asks for `one`. Returns how long the reader waited.
    async fn collide() -> Duration {
        let site = Site::new().await;
        let mut reader = site.connect().await;
        let mut eye = site.root().await;
        let pid = number(&mut reader, "select pg_backend_pid()::bigint").await;
        let of_reader = format!("where pid = {pid} and not granted");
        let stuck = format!("select exists(select from pg_locks {of_reader})");
        run(&mut reader, "begin; select from three").await;

        let (url, small, limits) = (site.url(), plan(&[THREE_TABLES]), MigrateLimits::default());
        let migrate = succeed(&url, &small, &limits);
        let read = async {
            let waited = loop {
                until(&mut eye, &waits("three", CHANGE, 0)).await;
                let answered = Cell::new(false);
                let ask = async {
                    let asked = Instant::now();
                    run(&mut reader, "savepoint before; select from one").await;
                    answered.set(true);
                    asked.elapsed()
                };
                let watch = async {
                    let mut blocked = false;
                    while !answered.get() {
                        blocked |= holds(&mut eye, &stuck).await;
                        tick().await;
                    }
                    blocked
                };
                let (waited, blocked) = tokio::join!(ask, watch);
                if blocked {
                    break waited;
                }
                // The attempt ended a moment too early: no collision. Wait for the next one.
                run(&mut reader, "rollback to savepoint before").await;
            };
            run(&mut reader, "commit").await;
            waited
        };
        let (applied, waited) = tokio::join!(migrate, read);

        assert_eq!(applied, [1]);
        let refused = refusals();
        assert!(!refused.is_empty());
        let in_time = refused.iter().all(|r| r.sqlstate == "55P03");
        assert!(in_time, "{refused:?}");
        waited
    }

    /// Without a limit of its own the migration holds the reader for one second, until
    /// PostgreSQL finds the deadlock. With it, 200 ms. The line between them leaves half a
    /// second to a slow machine, and only the time may need a fresh attempt.
    #[tokio::test]
    async fn the_migration_gives_way_to_a_reader() {
        let limit = Duration::from_millis(700);
        let mut waits = vec![collide().await];
        while waits.len() < 3 && waits.iter().all(|wait| *wait > limit) {
            waits.push(collide().await);
        }
        assert!(waits.iter().any(|wait| *wait <= limit), "{waits:?}");
    }

    /// Four readers, each in its own session. `calm` gives them a pause between two pages.
    async fn crowd() -> Duration {
        let site = Site::new().await;
        let mut eye = site.root().await;
        let (calm, stop) = (Cell::new(false), Cell::new(false));
        let mut readers = Vec::new();
        for _ in 0..4 {
            let mut conn = site.connect().await;
            let (calm, stop) = (&calm, &stop);
            readers.push(async move {
                let mut longest = Duration::ZERO;
                while !stop.get() {
                    run(&mut conn, "begin").await;
                    for table in ["three", "two", "one"] {
                        let asked = Instant::now();
                        run(&mut conn, &format!("select count(*) from {table}")).await;
                        longest = longest.max(asked.elapsed());
                    }
                    run(&mut conn, "commit").await;
                    if calm.get() {
                        // pack-lint: allow-sleep the pause is the load, nothing waits for it
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
                longest
            });
        }
        let (url, small, limits) = (site.url(), plan(&[THREE_TABLES]), MigrateLimits::default());
        let done = Cell::new(false);
        let migrate = async {
            let applied = succeed(&url, &small, &limits).await;
            done.set(true);
            stop.set(true);
            applied
        };
        // Readers without any pause can keep a migration out for ever. So they slow down
        // after three refused attempts.
        let slow_down = async {
            while !done.get() && tries(&mut eye, 1).await < 4 {
                tick().await;
            }
            calm.set(true);
        };
        let all = futures::future::join_all(readers);
        let (applied, longest, ()) = tokio::join!(migrate, all, slow_down);
        assert_eq!(applied, [1]);
        longest.into_iter().max().expect("four readers")
    }

    /// No reader gets an error (`run` panics), and none waits for one second: then
    /// PostgreSQL would look for a deadlock and could end the reader. Three locks of at most
    /// 200 ms leave 400 ms to a slow machine; only the time may need a fresh attempt.
    #[tokio::test]
    async fn readers_without_a_pause_get_no_error() {
        let limit = Duration::from_secs(1);
        let mut longest = vec![crowd().await];
        while longest.len() < 3 && longest.iter().all(|wait| *wait >= limit) {
            longest.push(crowd().await);
        }
        assert!(longest.iter().any(|wait| *wait < limit), "{longest:?}");
    }
}

mod vacuum {
    use super::*;
    use support::{holds, succeed, until, waits};

    /// A name that needs its quotes, as written in SQL.
    const ODD: &str = r#""Odd ""x""""#;
    const CHANGE_ODD: &str = r#"alter table "Odd ""x""" add column extra int"#;

    /// The session stands for an autovacuum worker: PostgreSQL ends that one when somebody
    /// has waited for its table for one second (`deadlock_timeout`).
    #[tokio::test]
    async fn is_asked_to_leave_without_stopping_anyone() {
        let site = Site::new().await;
        let (mut eye, mut foreign) = (site.root().await, site.root().await);
        let (mut vacuum, mut visitor) = (site.connect().await, site.connect().await);
        run(&mut vacuum, &format!("create table {ODD} (id int)")).await;
        // Tables that the migrator may not lock. They must not stop the rest.
        for n in 1..=4 {
            run(&mut foreign, &format!("create table foreign_{n} ()")).await;
        }
        run(
            &mut foreign,
            "begin; lock table foreign_1, foreign_2, foreign_3, foreign_4
                 in share update exclusive mode",
        )
        .await;
        run(
            &mut vacuum,
            &format!("begin; lock table {ODD} in share update exclusive mode"),
        )
        .await;
        // Longer than an attempt of the migration, shorter than the wait for a vacuum.
        run(&mut visitor, "set lock_timeout = '500ms'").await;

        let (url, small) = (site.url(), plan(&[CHANGE_ODD]));
        let limits = quick(Duration::from_secs(30));
        let migrate = succeed(&url, &small, &limits);
        let leave = async {
            let asked = waits(ODD, VACUUM, 0);
            loop {
                until(&mut eye, &asked).await;
                run(&mut visitor, &format!("select from {ODD}")).await;
                run(&mut visitor, &format!("insert into {ODD} values (1)")).await;
                if holds(&mut eye, &asked).await {
                    break;
                }
            }
            until(&mut eye, &waits(ODD, VACUUM, 1000)).await;
            run(&mut vacuum, "rollback").await;
        };
        let (applied, ()) = tokio::join!(migrate, leave);
        assert_eq!(applied, [1]);
        assert!(!refusals().is_empty());
    }

    /// A VACUUM that somebody started by hand stays. The attempts go on, and the first one
    /// after its end succeeds.
    #[tokio::test]
    async fn that_stays_does_not_end_the_run() {
        let site = Site::new().await;
        let (mut eye, mut vacuum) = (site.root().await, site.connect().await);
        run(
            &mut vacuum,
            "begin; lock table one in share update exclusive mode",
        )
        .await;

        let (url, small) = (site.url(), plan(&["alter table one add column extra int"]));
        let limits = quick(Duration::from_secs(30));
        let migrate = succeed(&url, &small, &limits);
        let leave = async {
            until(&mut eye, &waits("one", VACUUM, 1000)).await;
            until(&mut eye, &waits("one", CHANGE, 0)).await;
            run(&mut vacuum, "rollback").await;
        };
        let (applied, ()) = tokio::join!(migrate, leave);
        assert_eq!(applied, [1]);
    }
}

mod give_up {
    use super::*;
    use sqlx::migrate::Migrate;
    use support::{fail, has_table, number, recorded, succeed, tries, until};

    #[tokio::test]
    async fn on_a_lock_that_is_never_given_back() {
        let site = Site::new().await;
        let (mut eye, mut reader) = (site.root().await, site.connect().await);
        run(&mut reader, "begin; select from one").await;
        let small = plan(&[
            "create table finished ()",
            "select nextval('tries_2'); create table half (); alter table one add column x int",
            "select nextval('tries_3'); create table later ()",
        ]);
        let url = site.url();

        let begin = Instant::now();
        let error = fail(&url, &small, &quick(Duration::from_secs(2))).await;
        let took = begin.elapsed();

        // The limit, one attempt with its pause, and time for a slow machine.
        assert!(took >= Duration::from_secs(2), "{took:?}");
        assert!(took < Duration::from_secs(10), "{took:?}");
        let times = tries(&mut eye, 2).await;
        assert!(times >= 3, "only {times} attempts");
        let start = "migration 2: other sessions kept its tables locked; gave up after ";
        let end = format!(" and {times} attempts; nothing of it was applied");
        let told = (2..=took.as_secs()).any(|s| error.contains(&format!("{start}{s} s{end}")));
        assert!(told, "{error}");

        // One line for every refused attempt, also for the last one.
        let refused = refusals();
        assert_eq!(refused.len(), usize::try_from(times).unwrap());
        for (attempt, line) in (1..).zip(&refused) {
            assert_eq!(line.version, Some(2), "{line:?}");
            assert_eq!(line.attempt, attempt, "{line:?}");
            assert_eq!(line.limit_ms, 2000, "{line:?}");
        }

        // What was finished stays, the rest left nothing, and no session stays behind.
        assert!(has_table(&mut eye, "finished").await);
        assert!(!has_table(&mut eye, "half").await);
        assert!(!has_table(&mut eye, "later").await);
        assert_eq!(recorded(&mut eye).await, [1]);
        assert_eq!(tries(&mut eye, 3).await, 0);
        until(
            &mut eye,
            "select not exists(select from pg_locks where locktype = 'advisory'
                 and database = (select oid from pg_database where datname = current_database()))",
        )
        .await;

        run(&mut reader, "rollback").await;
        let applied = succeed(&url, &small, &quick(Duration::from_secs(20))).await;
        assert_eq!(applied, [2, 3]);
    }

    /// Two migrations are refused for 3 s each. Together that is more than the limit of 5 s.
    #[tokio::test]
    async fn each_finished_migration_starts_a_new_limit() {
        let site = Site::new().await;
        let small = plan(&[
            "select refuse_for('tries_1', 3000, '55P03')",
            "select refuse_for('tries_2', 3000, '55P03')",
        ]);
        let begin = Instant::now();
        let applied = succeed(&site.url(), &small, &quick(Duration::from_secs(5))).await;
        assert_eq!(applied, [1, 2]);
        assert!(begin.elapsed() >= Duration::from_secs(5), "proves nothing");
    }

    /// Slow work before the first refusal is no waiting.
    #[tokio::test]
    async fn the_time_counts_from_the_first_refusal() {
        let site = Site::new().await;
        let small = plan(&["select pg_sleep(1.5); select refuse_times('tries_1', 1, '55P03')"]);
        let applied = succeed(&site.url(), &small, &quick(Duration::from_secs(1))).await;
        assert_eq!(applied, [1]);
        assert_eq!(refusals().len(), 1);
    }

    /// Another run that never ends. This is not the fault of a migration, so none is named.
    #[tokio::test]
    async fn on_another_run_that_never_ends() {
        let site = Site::new().await;
        let (mut eye, mut other) = (site.root().await, site.connect().await);
        other.lock().await.expect("the lock of sqlx");
        let small = plan(&["select nextval('tries_1')"]);
        let url = site.url();

        let error = fail(&url, &small, &quick(Duration::from_secs(1))).await;
        let sentence = "another run of the migrations kept its lock; gave up after ";
        assert!(error.contains(sentence), "{error}");
        let refused = refusals();
        assert!(refused.len() >= 2, "{refused:?}");
        for line in &refused {
            assert_eq!(line.version, None, "{line:?}");
            assert_eq!(line.sqlstate, "55P03", "{line:?}");
        }
        assert_eq!(tries(&mut eye, 1).await, 0);

        other.unlock().await.expect("give the lock back");
        let applied = succeed(&url, &small, &quick(Duration::from_secs(20))).await;
        assert_eq!(applied, [1]);
        assert_eq!(number(&mut eye, "select last_value from tries_1").await, 1);
    }
}

mod errors {
    use super::*;
    use support::{fail, has_table, tries};

    /// The migration must fail after one attempt, without a WARN line. Returns the error.
    async fn tried_once(sql: &'static str) -> String {
        let site = Site::new().await;
        let small = plan(&["create table finished ()", sql]);
        let error = fail(&site.url(), &small, &quick(Duration::from_secs(20))).await;
        let mut eye = site.root().await;
        assert_eq!(tries(&mut eye, 2).await, 1, "{sql}: {error}");
        assert_eq!(refusals().len(), 0, "{sql}: {error}");
        assert!(has_table(&mut eye, "finished").await, "{sql}: {error}");
        error
    }

    #[tokio::test]
    async fn wrong_sql_is_tried_once() {
        let error = tried_once("select nextval('tries_2'); select no_such_function()").await;
        assert!(error.contains("no_such_function"), "{error}");
    }

    #[tokio::test]
    async fn a_unique_violation_is_tried_once() {
        let sql = "select nextval('tries_2'); insert into keyed values (1), (1)";
        let error = tried_once(sql).await;
        assert!(error.contains("keyed_pkey"), "{error}");
    }

    /// Other codes that sound like waiting: a serialization failure, a cancelled statement,
    /// an object in use.
    #[tokio::test]
    async fn only_two_codes_are_repeated() {
        for sql in [
            "select refuse_times('tries_2', 9, '40001')",
            "select refuse_times('tries_2', 9, '57014')",
            "select refuse_times('tries_2', 9, '55006')",
        ] {
            let error = tried_once(sql).await;
            assert!(error.contains("refused on purpose"), "{sql}: {error}");
        }
    }
}

mod attempts {
    use super::*;
    use support::{PASSWORD, log, number, recorded, succeed, tries};

    /// Writes down its session, its start and its `lock_timeout`; the third attempt succeeds.
    const DIARY: &str = "do $$ declare n bigint := nextval('tries_1'); begin
            perform setval(format('pid_%s', n), pg_backend_pid());
            perform setval(format('at_%s', n),
                (extract(epoch from clock_timestamp()) * 1000)::bigint);
            perform setval(format('patience_%s', n), setting::bigint)
                from pg_settings where name = 'lock_timeout';
            if n < 3 then
                raise exception 'refused on purpose' using errcode = '55P03';
            end if;
        end $$";

    /// A session that sqlx leaves after an error still holds its lock for all migrations.
    #[tokio::test]
    async fn each_one_has_a_new_session_and_a_pause_before_it() {
        let site = Site::new().await;
        let small = plan(&[DIARY]);
        let applied = succeed(&site.url(), &small, &MigrateLimits::default()).await;
        assert_eq!(applied, [1]);

        let mut eye = site.root().await;
        let (mut pids, mut times) = (Vec::new(), Vec::new());
        for n in 1..=3 {
            let pid = format!("select last_value from pid_{n}");
            pids.push(number(&mut eye, &pid).await);
            let time = format!("select last_value from at_{n}");
            times.push(number(&mut eye, &time).await);
            let patience = format!("select last_value from patience_{n}");
            assert_eq!(number(&mut eye, &patience).await, 200, "attempt {n}");
        }
        pids.sort_unstable();
        pids.dedup();
        assert_eq!(pids.len(), 3, "a session was used again");
        let refused = refusals();
        assert_eq!(refused.len(), 2);
        for (line, pair) in refused.iter().zip(times.windows(2)) {
            assert!((300..=700).contains(&line.pause_ms), "{line:?}");
            // Two milliseconds for rounding.
            let gap = pair[1] - pair[0];
            assert!(gap + 2 >= line.pause_ms, "{gap} ms: {line:?}");
        }
    }

    #[tokio::test]
    async fn the_pause_is_random_within_its_range() {
        let site = Site::new().await;
        let small = plan(&["select refuse_times('tries_1', 12, '40P01')"]);
        let limits = MigrateLimits {
            pause: Duration::from_millis(20)..=Duration::from_millis(80),
            ..MigrateLimits::default()
        };
        assert_eq!(succeed(&site.url(), &small, &limits).await, [1]);
        let mut pauses: Vec<i64> = refusals().iter().map(|r| r.pause_ms).collect();
        assert_eq!(pauses.len(), 12);
        assert!(pauses.iter().all(|p| (20..=80).contains(p)), "{pauses:?}");
        pauses.sort_unstable();
        pauses.dedup();
        assert!(pauses.len() >= 3, "not random: {pauses:?}");
    }

    /// The report and the log of a run with refusals in the middle.
    #[tokio::test]
    async fn are_reported_and_logged() {
        let site = Site::new().await;
        let small = plan(&[
            "select nextval('tries_1')",
            "select refuse_times('tries_2', 2, '55P03')",
            "select refuse_times('tries_3', 1, '40P01')",
            "select nextval('tries_4')",
        ]);
        let (url, limits) = (site.url(), quick(Duration::from_secs(20)));
        assert_eq!(succeed(&url, &small, &limits).await, [1, 2, 3, 4]);

        let lines: Vec<(Option<i64>, i64, String)> = refusals()
            .into_iter()
            .map(|r| (r.version, r.attempt, r.sqlstate))
            .collect();
        let expected = [(2, 1, "55P03"), (2, 2, "55P03"), (3, 1, "40P01")];
        assert_eq!(
            lines,
            expected.map(|(version, attempt, code)| (Some(version), attempt, code.to_owned()))
        );
        assert!(!log().contains(PASSWORD), "the log shows the password");
        assert!(!log().contains("postgres://"), "the log shows the URL");

        let mut eye = site.root().await;
        for (n, times) in [(1, 1), (2, 3), (3, 2), (4, 1)] {
            assert_eq!(tries(&mut eye, n).await, times, "migration {n}");
        }
        assert_eq!(recorded(&mut eye).await, [1, 2, 3, 4]);
        let again = succeed(&url, &small, &limits).await;
        assert!(again.is_empty(), "{again:?}");
    }
}

mod runs {
    use super::*;
    use support::{fail, recorded, succeed, tries, until, until_refused};

    /// Works until the table `gate` has a row, and never waits for a lock.
    const WORK: &str = "select nextval('tries_1');
        do $$ begin
            for i in 1..6000 loop
                exit when exists(select from gate);
                perform pg_sleep(0.01);
            end loop;
        end $$";

    /// A run waits for the lock that sqlx holds for all migrations of this database.
    const QUEUED: &str = "select exists(select from pg_locks
        where locktype = 'advisory' and not granted
            and database = (select oid from pg_database where datname = current_database()))";

    /// The second run knows one migration more, as after a newer release. The first one
    /// finishes while the second waits: what was applied before must be read after that.
    #[tokio::test]
    async fn two_at_once_apply_everything_once() {
        let site = Site::new().await;
        let (mut eye, mut keeper) = (site.root().await, site.root().await);
        let (second, third) = ("select nextval('tries_2')", "select nextval('tries_3')");
        let old = plan(&[WORK, second, third]);
        let new = plan(&[WORK, second, third, "select nextval('tries_4')"]);
        // Time enough for the first run to finish during one wait of the second.
        let limits = MigrateLimits {
            lock_timeout: Duration::from_secs(3),
            ..quick(Duration::from_secs(30))
        };
        let url = site.url();

        let first = succeed(&url, &old, &limits);
        let later = async {
            until(&mut eye, "select is_called from tries_1").await;
            succeed(&url, &new, &limits).await
        };
        let open = async {
            until_refused(1).await;
            until(&mut keeper, QUEUED).await;
            run(&mut keeper, "insert into gate values (1)").await;
        };
        let (first, later, ()) = tokio::join!(first, later, open);

        assert_eq!(first, [1, 2, 3]);
        assert_eq!(later, [4], "a run reports only its own migrations");
        for line in refusals() {
            assert_eq!(line.version, None, "{line:?}");
            assert_eq!(line.sqlstate, "55P03", "{line:?}");
        }
        for n in 1..=4 {
            assert_eq!(tries(&mut eye, n).await, 1, "migration {n}");
        }
        assert_eq!(recorded(&mut eye).await, [1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn one_after_a_failed_one() {
        let site = Site::new().await;
        let first = "select nextval('tries_1')";
        let (url, limits) = (site.url(), quick(Duration::from_secs(20)));
        let broken = plan(&[first, "select no_such_function()"]);
        let error = fail(&url, &broken, &limits).await;
        assert!(error.contains("no_such_function"), "{error}");
        let repaired = plan(&[first, "select nextval('tries_2')"]);
        assert_eq!(succeed(&url, &repaired, &limits).await, [2]);
        assert_eq!(tries(&mut site.root().await, 1).await, 1);
    }
}

mod no_transaction {
    use super::*;
    use support::{fail, has_table, tries};

    /// Such a migration can leave a half-built index, so it can neither be repeated nor
    /// given up. The run refuses it before it applies anything.
    #[tokio::test]
    async fn is_refused_before_anything_runs() {
        let site = Site::new().await;
        let mut small = plan(&["create table finished ()", "select nextval('tries_2')"]);
        small.migrations.to_mut()[1].no_tx = true;
        let error = fail(&site.url(), &small, &quick(Duration::from_secs(5))).await;
        assert!(error.contains("migration 2"), "{error}");
        assert!(error.contains("no-transaction"), "{error}");
        let mut eye = site.root().await;
        assert!(!has_table(&mut eye, "finished").await);
        assert_eq!(tries(&mut eye, 2).await, 0);
    }
}
