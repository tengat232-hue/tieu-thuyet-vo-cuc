//! Acceptance tests of ST-02 in `governance`: the audit rows by time for the control room.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
#![allow(clippy::pedantic)]

#[path = "support/st02_support.rs"]
mod support;

mod feed {
    use governance::api::{AuditCursor, AuditSummary, audit_until};
    use kernel::UserId;
    use platform::testing::TestDb;

    use super::support::{beside, number, sec, sql};

    /// The ids come from a sequence and the times from the clock of the request, so a row with
    /// a later id can have an earlier time.
    #[tokio::test]
    async fn audit_by_time() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        assert_eq!(audit_until(&mut conn, None, sec(0), 9).await.unwrap(), []);
        let actor = UserId::new();
        let mut wanted = Vec::new();
        for second in [4, 1, 3, 3, 2, 6] {
            let at = sql(sec(second));
            let id = number(
                &mut conn,
                &format!(
                    "insert into governance.audit_log (at, actor_id, action, target_type, target_id)
                     values ({at}, '{actor}', 'user.suspend', 'user', 'u{second}') returning id"
                ),
            )
            .await;
            wanted.push(AuditSummary {
                id,
                at: sec(second),
                actor_id: Some(actor),
                action: "user.suspend".to_owned(),
                target_type: "user".to_owned(),
                target_id: format!("u{second}"),
            });
        }
        wanted.sort_by_key(|row| (row.at.as_offset(), row.id));

        let all = audit_until(&mut conn, None, sec(6), 9).await.unwrap();
        assert_eq!(all, wanted);
        let early = audit_until(&mut conn, None, sec(5), 2).await.unwrap();
        assert_eq!(early, wanted[3..5]);
        for (place, row) in wanted.iter().enumerate() {
            let after = Some(AuditCursor {
                at: row.at,
                id: row.id,
            });
            let next = audit_until(&mut conn, after, sec(6), 2).await.unwrap();
            let end = wanted.len().min(place + 3);
            assert_eq!(next, wanted[place + 1..end], "after {place}");
            let next = audit_until(&mut conn, after, sec(5), 9).await.unwrap();
            let end = 5.max(place + 1);
            assert_eq!(next, wanted[place + 1..end], "after {place}, until 5");
        }
    }
}
