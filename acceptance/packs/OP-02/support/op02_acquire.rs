//! `Db::acquire` names the reason, and does not press a database that is down.

use std::time::{Duration, Instant};

use futures::future::join_all;
use kernel::AppError;
use platform::testing::TestDb;
use platform::with_tx;

use crate::common::{Gate, Proxy, password};

fn cause(error: AppError) -> String {
    assert_eq!((error.status, error.code), (500, "internal.error"));
    format!("{:#}", error.source.expect("the cause is kept"))
}

#[tokio::test]
async fn a_refused_connection_is_named_for_everybody() {
    let test = TestDb::new().await;
    let mut proxy = Proxy::start().await;
    let db = proxy.db(test.name(), 5).await;
    let mut conn = db.acquire().await.expect("the database runs");
    let one: i32 = sqlx::query_scalar("select 1")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(one, 1);
    drop(conn);

    proxy.stop_listening().await;
    let started = Instant::now();
    // Five requests at the same moment: only one may look for the reason, and
    // all of them name it.
    let answers = join_all((0..5).map(|_| db.acquire())).await;
    let mut causes: Vec<String> = answers
        .into_iter()
        .map(|answer| cause(answer.map(drop).expect_err("the database is down")))
        .collect();
    let (ping, transaction) = tokio::join!(db.ping(), with_tx(&db, |_| Box::pin(async { Ok(()) })));
    causes.push(cause(ping.unwrap_err()));
    causes.push(cause(transaction.unwrap_err()));
    assert!(
        started.elapsed() < Duration::from_secs(25),
        "{:?}",
        started.elapsed()
    );
    for cause in causes {
        assert!(cause.contains("refused"), "without the reason: {cause}");
        assert!(!cause.contains(&password()), "the password is in the cause");
    }
}

#[tokio::test]
async fn one_extra_attempt_in_ten_seconds() {
    let test = TestDb::new().await;
    let proxy = Proxy::start().await;
    // The only connection is taken, so the pool itself opens none: every new
    // connection is the extra attempt that looks for the reason.
    let db = proxy.db(test.name(), 1).await;
    let _held = db.acquire().await.expect("the only connection");
    let before = proxy.accepted();

    let copies: Vec<_> = (0..5).map(|_| db.clone()).collect();
    for answer in join_all(copies.iter().map(|db| db.acquire())).await {
        let cause = cause(answer.map(drop).expect_err("no connection is free"));
        assert!(cause.contains("all connections are in use"), "{cause}");
    }
    assert_eq!(proxy.accepted() - before, 1, "5 s: one attempt for all");

    let second = db.acquire().await.map(drop).expect_err("still taken");
    assert!(cause(second).contains("all connections are in use"));
    assert_eq!(
        proxy.accepted() - before,
        1,
        "10 s: none within ten seconds"
    );

    // The next waits end about 10 s and 15 s after the first attempt: exactly one
    // of the two may try again.
    for _ in 0..2 {
        db.acquire().await.map(drop).expect_err("still taken");
    }
    assert_eq!(proxy.accepted() - before, 2, "20 s: one more");
}

#[tokio::test]
async fn an_old_reason_does_not_outlive_the_outage() {
    let test = TestDb::new().await;
    let proxy = Proxy::start().await;
    let db = proxy.db(test.name(), 2).await;
    db.ping().await.expect("the database runs");
    for _ in 0..2 {
        proxy.set(Gate::Shut);
        let gone = db
            .acquire()
            .await
            .map(drop)
            .expect_err("the database is gone");
        let cause = cause(gone);
        assert!(!cause.is_empty() && !cause.contains(&password()), "{cause}");
        proxy.set(Gate::Open);
        // At once, not after the ten seconds.
        let started = Instant::now();
        db.acquire().await.map(drop).expect("the database is back");
        assert!(started.elapsed() < Duration::from_secs(4));
    }
}
