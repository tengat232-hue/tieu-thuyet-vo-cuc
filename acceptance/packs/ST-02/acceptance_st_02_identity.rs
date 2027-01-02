//! Acceptance tests of ST-02 in `identity`: the new accounts for the control room.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
#![allow(clippy::pedantic)]

#[path = "support/st02_support.rs"]
mod support;

mod feed {
    use identity::api::{AccountCursor, NewAccount, recent_accounts};
    use platform::testing::TestDb;

    use super::support::{beside, has_index, person, run, sec};

    #[tokio::test]
    async fn new_accounts() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let none = recent_accounts(&mut conn, None, sec(0), 10).await.unwrap();
        assert_eq!(none, []);

        // Two at the same time, and one that has left again.
        let mut wanted = Vec::new();
        for (handle, second) in [
            ("a", 1),
            ("b", 2),
            ("c", 2),
            ("d", 3),
            ("gone", 3),
            ("e", 5),
        ] {
            let id = person(&mut conn, handle, sec(second)).await;
            if handle != "gone" {
                wanted.push(NewAccount {
                    id,
                    at: sec(second),
                    display_name: format!("Bạn {handle}"),
                });
            }
        }
        run(
            &mut conn,
            "update identity.users set status = 'deleted', deleted_at = now()
             where handle = 'gone'",
        )
        .await;
        wanted.sort_by_key(|account| (account.at.as_offset(), account.id.as_uuid()));

        // Without a cursor the newest ones, the newest last; the end belongs to it.
        let all = recent_accounts(&mut conn, None, sec(5), 10).await.unwrap();
        assert_eq!(all, wanted);
        let early = recent_accounts(&mut conn, None, sec(4), 2).await.unwrap();
        assert_eq!(early, wanted[2..4]);
        // With a cursor the first ones after it, also between two of the same time.
        for (place, account) in wanted.iter().enumerate() {
            let after = Some(AccountCursor {
                at: account.at,
                id: account.id,
            });
            let next = recent_accounts(&mut conn, after, sec(5), 2).await.unwrap();
            let end = wanted.len().min(place + 3);
            assert_eq!(next, wanted[place + 1..end], "after {place}");
            let none = recent_accounts(&mut conn, after, account.at, 9).await;
            let same_time = wanted[place + 1..]
                .iter()
                .filter(|other| other.at == account.at)
                .count();
            assert_eq!(none.unwrap().len(), same_time, "until the same time");
        }
        assert!(has_index(&mut conn, "identity.users", "created_at, id", "").await);
    }
}
