//! Acceptance tests of ST-02 in `moderation`: the decisions up to a time for the control room.
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not change this file.
#![allow(clippy::pedantic)]

#[path = "support/st02_support.rs"]
mod support;

mod feed {
    use kernel::{CaseId, StoryId, UserId};
    use moderation::api::{
        DecisionAction, DecisionCursor, DecisionSummary, ReasonCode, TargetRef, decisions_until,
    };
    use platform::testing::TestDb;
    use uuid::Uuid;

    use super::support::{beside, has_index, run, sec, sql};

    #[tokio::test]
    async fn decisions_by_time() {
        let t = TestDb::new().await;
        let mut conn = beside(&t).await;
        let none = decisions_until(&mut conn, None, sec(0), 9).await.unwrap();
        assert_eq!(none, []);
        let by = UserId::new();
        let mut wanted = Vec::new();
        for (second, state) in [
            (4, "resolved"),
            (1, "resolved"),
            (3, "resolved"),
            (3, "resolved"),
            (2, "resolved"),
            (6, "resolved"),
            (3, "open"),
        ] {
            let (id, story) = (Uuid::now_v7(), StoryId::new());
            let at = sql(sec(second));
            let decided = if state == "open" {
                "null, null, null, null".to_owned()
            } else {
                format!("'hide', 'spam', '{by}', {at}")
            };
            run(
                &mut conn,
                &format!(
                    "insert into moderation.moderation_cases (id, kind, target_type, target_id,
                         state, sla_minutes, due_at, decision, decision_reason, decided_by,
                         decided_at)
                     values ('{id}', 'content_report', 'story', '{story}', '{state}', 60,
                         '2027-01-16 10:00Z', {decided})"
                ),
            )
            .await;
            if state != "open" {
                wanted.push(DecisionSummary {
                    case_id: CaseId::from_uuid(id),
                    at: sec(second),
                    target: TargetRef::Story(story),
                    action: DecisionAction::Hide,
                    reason: Some(ReasonCode::Spam),
                    decided_by: Some(by),
                });
            }
        }
        wanted.sort_by_key(|row| (row.at.as_offset(), row.case_id.as_uuid()));

        let all = decisions_until(&mut conn, None, sec(6), 9).await.unwrap();
        assert_eq!(all, wanted);
        let early = decisions_until(&mut conn, None, sec(5), 2).await.unwrap();
        assert_eq!(early, wanted[3..5]);
        for (place, row) in wanted.iter().enumerate() {
            let after = Some(DecisionCursor {
                at: row.at,
                id: row.case_id,
            });
            let next = decisions_until(&mut conn, after, sec(6), 2).await.unwrap();
            let end = wanted.len().min(place + 3);
            assert_eq!(next, wanted[place + 1..end], "after {place}");
            let next = decisions_until(&mut conn, after, sec(5), 9).await.unwrap();
            let end = 5.max(place + 1);
            assert_eq!(next, wanted[place + 1..end], "after {place}, until 5");
        }
        let table = "moderation.moderation_cases";
        assert!(has_index(&mut conn, table, "decided_at, id", "decision IS NOT NULL").await);
    }
}
