//! Acceptance tests for CN-03 (one case per problem, its deadline, the order of the queue).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn03_support.rs"]
mod support;

use std::sync::Arc;

use kernel::{CaseId, ChapterId, CommentId, Event, StoryId, UserId};
use moderation::api::testing::{self, CaseKind};
use moderation::api::{self, DecisionAction, DecisionCursor, ReasonCode, TargetRef, events};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, Row};
use support::{ProductionDb, Random, Statements, orders, run};
use tokio::sync::Barrier;
use tokio::task::JoinSet;
use uuid::Uuid;

/// The codes, their texts and the hours of ALGORITHMS-R1 §16.
#[rustfmt::skip]
const REASONS: &[(ReasonCode, &str, f64, &str)] = &[
    (ReasonCode::Spam, "spam", 24.0, "Quảng cáo hoặc nội dung lặp lại"),
    (ReasonCode::Harassment, "harassment", 12.0, "Xúc phạm hoặc quấy rối người khác"),
    (ReasonCode::Hate, "hate", 12.0, "Kích động thù ghét"),
    (ReasonCode::Violence, "violence", 2.0, "Bạo lực vượt quá giới hạn cho phép"),
    (ReasonCode::Sexual, "sexual", 12.0, "Nội dung tình dục không được phép"),
    (ReasonCode::Minors, "minors", 2.0, "Nội dung gây hại cho trẻ em"),
    (ReasonCode::Copyright, "copyright", 24.0, "Có dấu hiệu vi phạm bản quyền"),
    (ReasonCode::Other, "other", 24.0, "Vi phạm quy định cộng đồng"),
    // For decisions only.
    (ReasonCode::NotReady, "not_ready", 0.0, "Truyện chưa đủ nội dung để đăng"),
    (ReasonCode::WrongInfo, "wrong_info", 0.0,
     "Tên, bìa, thể loại hoặc giới thiệu chưa đúng với truyện"),
];

/// The reasons that a report may have.
const REPORTS: usize = 8;

/// Hours from the creation of a case to its deadline.
fn hours(sla: f64, reporters: u32) -> f64 {
    sla / (1.0 + f64::from(reporters.max(1)).log2())
}

/// A story that waits for its review has 12 hours, every other case without a reason 24.
fn sla(kind: CaseKind, reason: Option<usize>) -> f64 {
    let of_kind = match kind {
        CaseKind::StoryReview => 12.0,
        _ => 24.0,
    };
    reason.map_or(of_kind, |place| REASONS[place].2.min(of_kind))
}

async fn ensure(
    conn: &mut PgConnection,
    kind: CaseKind,
    reason: Option<ReasonCode>,
    target: TargetRef,
    reporters: u32,
) -> CaseId {
    testing::ensure_case(conn, kind, reason, target, reporters)
        .await
        .unwrap_or_else(|e| panic!("ensure_case: {e:?}"))
}

async fn spam(conn: &mut PgConnection, target: TargetRef, reporters: u32) -> CaseId {
    let kind = CaseKind::ContentReport;
    ensure(conn, kind, Some(ReasonCode::Spam), target, reporters).await
}

/// Hours between creation and deadline, as the table holds them.
async fn due(conn: &mut PgConnection, case: CaseId) -> f64 {
    sqlx::query_scalar(
        "select (extract(epoch from due_at - created_at) / 3600)::float8
         from moderation.moderation_cases where id = $1",
    )
    .bind(case)
    .fetch_one(conn)
    .await
    .unwrap()
}

/// One millisecond is allowed for rounding.
fn same(seen: f64, wanted: f64) -> bool {
    (seen - wanted).abs() < 1.0 / 3_600_000.0
}

async fn set(conn: &mut PgConnection, case: CaseId, change: &str) {
    let sql = format!("update moderation.moderation_cases set {change} where id = '{case}'");
    run(conn, &sql).await;
}

fn comment() -> TargetRef {
    TargetRef::Comment(CommentId::new())
}

mod ensure_case {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
    async fn parallel_one_case() {
        const CALLS: u32 = 50;
        const ROUNDS: usize = 50;
        let db = ProductionDb::new().await;
        let targets: Vec<TargetRef> = (0..ROUNDS).map(|_| comment()).collect();
        let targets = Arc::new(targets);
        let start = Arc::new(Barrier::new(CALLS as usize));
        let mut calls = JoinSet::new();
        for reporters in 1..=CALLS {
            let mut conn = db.connect("vocuc_app").await;
            let (targets, start) = (targets.clone(), start.clone());
            calls.spawn(async move {
                let mut cases = Vec::new();
                for (round, target) in targets.iter().enumerate() {
                    start.wait().await;
                    // Another one arrives last each time.
                    let reporters = 1 + (reporters + round as u32 * 7) % CALLS;
                    cases.push(spam(&mut conn, *target, reporters).await);
                }
                cases
            });
        }
        let mut answers = Vec::new();
        // The first one that fails ends the test; the others would wait for it forever.
        while let Some(call) = calls.join_next().await {
            answers.push(call.expect("every call has an answer"));
        }
        let mut conn = db.connect("vocuc_app").await;
        for round in 0..ROUNDS {
            let case = answers[0][round];
            assert!(
                answers.iter().all(|cases| cases[round] == case),
                "round {round}: everybody gets the same case"
            );
            let seen = due(&mut conn, case).await;
            assert!(same(seen, hours(24.0, CALLS)), "round {round}: {seen} h");
        }
        let (cases, right): (i64, i64) = sqlx::query_as(
            "select count(*), count(*) filter (where report_count = 50 and state::text = 'open'
                 and kind::text = 'content_report' and target_type::text = 'comment')
             from moderation.moderation_cases",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!((cases, right), (ROUNDS as i64, ROUNDS as i64));

        // After it is closed, a new report opens a second case; the old one stays as it is.
        for closed in ["resolved", "dismissed"] {
            let target = comment();
            let old = spam(&mut conn, target, 4).await;
            assert_eq!(spam(&mut conn, target, 2).await, old);
            set(&mut conn, old, "state = 'in_review'").await;
            assert_eq!(spam(&mut conn, target, 3).await, old, "in review");
            set(&mut conn, old, &format!("state = '{closed}'")).await;
            let new = spam(&mut conn, target, 1).await;
            assert_ne!(new, old, "{closed}");
            assert!(same(due(&mut conn, new).await, 24.0));
            assert!(same(due(&mut conn, old).await, 8.0));
        }
        drop(conn);
        db.drop().await;
    }

    #[tokio::test]
    async fn deadline_of_reasons_and_reporters() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let kind = CaseKind::ContentReport;

        for (reporters, wanted) in [(0, 24.0), (1, 24.0), (2, 12.0), (4, 8.0), (8, 6.0)] {
            let target = comment();
            let case = spam(&mut conn, target, reporters).await;
            let seen = due(&mut conn, case).await;
            assert!(same(seen, wanted), "{reporters} reporters: {seen} h");
            // Fewer do not move it back, and a reason with more time does not either.
            let again = ensure(&mut conn, kind, Some(ReasonCode::Other), target, 1).await;
            assert_eq!(again, case);
            assert!(
                same(due(&mut conn, case).await, wanted),
                "{reporters}, then 1"
            );
        }
        for (place, (reason, code, ..)) in REASONS[..REPORTS].iter().enumerate() {
            let case = ensure(&mut conn, kind, Some(*reason), comment(), 1).await;
            let seen = due(&mut conn, case).await;
            assert!(same(seen, sla(kind, Some(place))), "{code}: {seen} h");
        }
        // The kind is the one of the first call, also when the second would have less time.
        let story = TargetRef::Story(StoryId::new());
        let case = ensure(&mut conn, CaseKind::Copyright, None, story, 0).await;
        assert!(same(due(&mut conn, case).await, 24.0));
        assert_eq!(
            ensure(&mut conn, CaseKind::StoryReview, None, story, 0).await,
            case
        );
        assert!(same(due(&mut conn, case).await, 12.0));
        let stored: (String, i32) = sqlx::query_as(
            "select kind::text, report_count from moderation.moderation_cases where id = $1",
        )
        .bind(case)
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!(stored, ("copyright".to_owned(), 0));

        // The same id as another kind of target is another problem.
        let id = Uuid::now_v7();
        let mut cases = Vec::new();
        for (target, name) in [
            (TargetRef::Story(StoryId::from_uuid(id)), "story"),
            (TargetRef::Chapter(ChapterId::from_uuid(id)), "chapter"),
            (TargetRef::Comment(CommentId::from_uuid(id)), "comment"),
            (TargetRef::User(UserId::from_uuid(id)), "user"),
        ] {
            let case = ensure(&mut conn, CaseKind::UserReport, None, target, 1).await;
            assert!(!cases.contains(&case), "{name}");
            cases.push(case);
            let stored: (String, Uuid) = sqlx::query_as(
                "select target_type::text, target_id from moderation.moderation_cases
                 where id = $1",
            )
            .bind(case)
            .fetch_one(&mut conn)
            .await
            .unwrap();
            assert_eq!(stored, (name.to_owned(), id));
        }
        drop(conn);
        db.drop().await;
    }

    #[tokio::test]
    async fn any_order_gives_the_same_deadline() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let kind = CaseKind::ContentReport;
        let four = [
            (ReasonCode::Spam, 2),
            (ReasonCode::Minors, 1),
            (ReasonCode::Harassment, 4),
            (ReasonCode::Other, 3),
        ];
        for order in orders(four.len()) {
            let target = comment();
            let mut last = f64::INFINITY;
            for place in &order {
                let (reason, reporters) = four[*place];
                let case = ensure(&mut conn, kind, Some(reason), target, reporters).await;
                let seen = due(&mut conn, case).await;
                assert!(seen <= last, "{order:?}: moved back to {seen} h");
                last = seen;
            }
            assert!(same(last, hours(2.0, 4)), "{order:?}: {last} h");
        }

        // Random reports against a simple count of the shortest time and the most people.
        let mut random = Random::new();
        let kinds = [
            CaseKind::StoryReview,
            CaseKind::ContentReport,
            CaseKind::UserReport,
            CaseKind::Copyright,
        ];
        for round in 0..40 {
            let target = comment();
            let (mut shortest, mut most) = (f64::INFINITY, 0);
            for _ in 0..=random.below(6) {
                let kind = random.pick(&kinds);
                let reason = random.next().is_multiple_of(4);
                let reason = (!reason).then(|| random.below(REPORTS));
                let reporters = random.below(300) as u32;
                shortest = shortest.min(sla(kind, reason));
                most = most.max(reporters);
                let code = reason.map(|place| REASONS[place].0);
                let case = ensure(&mut conn, kind, code, target, reporters).await;
                let seen = due(&mut conn, case).await;
                let wanted = hours(shortest, most);
                assert!(
                    same(seen, wanted),
                    "round {round}: {seen} h, not {wanted} h"
                );
            }
        }
        drop(conn);
        db.drop().await;
    }

    /// The deadline counts from the creation of the case, not from the last report. A lease
    /// that somebody holds is not touched.
    #[tokio::test]
    async fn later_report_counts_from_the_creation() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let target = comment();
        let case = spam(&mut conn, target, 1).await;
        let (lease, staff) = (Uuid::new_v4(), UserId::new());
        let change = format!(
            "created_at = '2027-01-15 10:00Z', due_at = '2027-01-16 10:00Z', state = 'in_review',
             lease_token = '{lease}', assigned_to = '{staff}', locked_until = '2027-01-15 10:05Z'"
        );
        set(&mut conn, case, &change).await;
        let counter = Statements::count(&mut conn).await;
        spam(&mut conn, target, 2).await;
        assert_eq!(counter.taken(), 1, "one statement, so nobody comes between");
        drop(counter);
        let row = sqlx::query(
            "select state::text = 'in_review' and created_at = '2027-01-15 10:00Z'
                 and due_at = '2027-01-15 22:00Z' and locked_until = '2027-01-15 10:05Z',
                 lease_token, assigned_to from moderation.moderation_cases where id = $1",
        )
        .bind(case)
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert!(
            row.get::<bool, _>(0),
            "due after 12 h, nothing else changes"
        );
        assert_eq!(row.get::<Uuid, _>(1), lease);
        assert_eq!(row.get::<Uuid, _>(2), staff.as_uuid());
        drop(conn);
        db.drop().await;
    }
}

mod queue {
    use super::*;

    #[tokio::test]
    async fn by_deadline_and_nobody_waits_forever() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let mut random = Random::new();
        // Minutes since the start: created, due. A harmless case is the very first.
        let mut model: Vec<(f64, f64, Uuid)> = Vec::new();
        for number in 0..150 {
            let created = if number == 0 {
                0
            } else {
                random.below(5 * 24 * 60)
            };
            let place = if number == 0 {
                0
            } else {
                random.below(REPORTS)
            };
            let (kind, reporters) = (CaseKind::ContentReport, 1 + random.below(20) as u32);
            let reporters = if number == 0 { 1 } else { reporters };
            let (target, reason) = (comment(), Some(REASONS[place].0));
            let case = ensure(&mut conn, kind, reason, target, 1).await;
            let change = format!(
                "created_at = '2027-01-15 10:00Z'::timestamptz + {created} * interval '1 min',
                 due_at = 'infinity'"
            );
            set(&mut conn, case, &change).await;
            assert_eq!(
                ensure(&mut conn, kind, reason, target, reporters).await,
                case
            );
            let minutes = 60.0 * hours(sla(kind, Some(place)), reporters);
            model.push((created as f64, created as f64 + minutes, case.as_uuid()));
        }
        let closed = model.pop().unwrap().2;
        set(&mut conn, CaseId::from_uuid(closed), "state = 'resolved'").await;
        let harmless = model[0];

        let queue: Vec<Uuid> = sqlx::query_scalar(
            "select id from moderation.moderation_cases
             where state::text in ('open', 'in_review') order by due_at, id",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        model.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
        let wanted: Vec<Uuid> = model.iter().map(|case| case.2).collect();
        assert_eq!(queue, wanted, "the first deadline comes first");
        // Only what was there before its deadline can come before the harmless case.
        let before = queue.iter().position(|id| *id == harmless.2).unwrap();
        assert!(
            before < model.len() - 1,
            "urgent cases that came later wait"
        );
        assert!(model[..before].iter().all(|case| case.0 < harmless.1));
        drop(conn);
        db.drop().await;
    }
}

mod facades {
    use super::*;

    #[tokio::test]
    async fn open_and_overdue_cases() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let counts = api::open_case_count(&mut conn).await.unwrap();
        assert_eq!((counts.open, counts.overdue), (0, 0));
        // Inside a transaction the clock of the database stands still.
        let mut tx = conn.begin().await.unwrap();
        for (state, due) in [
            ("open", "now()"),
            ("open", "now() - interval '1 microsecond'"),
            ("open", "now() + interval '1 microsecond'"),
            ("in_review", "now() - interval '3 days'"),
            ("resolved", "now() - interval '3 days'"),
            ("dismissed", "now() - interval '3 days'"),
        ] {
            let case = spam(&mut tx, comment(), 1).await;
            set(&mut tx, case, &format!("state = '{state}', due_at = {due}")).await;
        }
        let counts = api::open_case_count(&mut tx).await.unwrap();
        assert_eq!((counts.open, counts.overdue), (4, 2));
        tx.rollback().await.unwrap();
        drop(conn);
        db.drop().await;
    }

    #[tokio::test]
    async fn recent_decisions_in_pages() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        assert!(
            api::recent_decisions(&mut conn, None, 5)
                .await
                .unwrap()
                .is_empty()
        );
        let (staff, mut cases) = (UserId::new(), Vec::new());
        for number in 0..9 {
            let target = CommentId::new();
            let case = spam(&mut conn, TargetRef::Comment(target), 1).await;
            // Three decisions in the same second, three times. The last one has no reason.
            let (action, reason) = match number {
                8 => ("dismiss", "null"),
                _ => ("hide", "'hate'"),
            };
            let change = format!(
                "state = 'resolved', decision = '{action}', decision_reason = {reason},
                 decided_by = '{staff}',
                 decided_at = '2027-01-15 10:00Z'::timestamptz + {} * interval '1 s'",
                number / 3
            );
            set(&mut conn, case, &change).await;
            cases.push((number / 3, case.as_uuid(), target.as_uuid(), number == 8));
        }
        // An open case is no decision.
        spam(&mut conn, comment(), 1).await;
        cases.sort();

        let all = api::recent_decisions(&mut conn, None, 50).await.unwrap();
        let ids: Vec<Uuid> = all.iter().map(|d| d.case_id.as_uuid()).collect();
        let wanted: Vec<Uuid> = cases.iter().map(|case| case.1).collect();
        assert_eq!(ids, wanted, "the newest last");
        for (seen, case) in all.iter().zip(&cases) {
            let at = 1_800_007_200 + case.0;
            assert_eq!(seen.at.as_offset().unix_timestamp(), at);
            assert_eq!(
                seen.target,
                TargetRef::Comment(CommentId::from_uuid(case.2))
            );
            assert_eq!(seen.decided_by, Some(staff));
            let wanted = if case.3 {
                (DecisionAction::Dismiss, None)
            } else {
                (DecisionAction::Hide, Some(ReasonCode::Hate))
            };
            assert_eq!((seen.action, seen.reason), wanted);
        }
        // Without a cursor the newest ones; after a cursor the next ones, also in one second.
        let newest = api::recent_decisions(&mut conn, None, 4).await.unwrap();
        let ids: Vec<Uuid> = newest.iter().map(|d| d.case_id.as_uuid()).collect();
        assert_eq!(ids, wanted[5..]);
        for limit in [1_u32, 2, 9] {
            let mut ids = vec![wanted[0]];
            let mut last = (all[0].at, all[0].case_id);
            loop {
                let (at, id) = last;
                let cursor = DecisionCursor { at, id };
                let page = api::recent_decisions(&mut conn, Some(cursor), limit).await;
                let page = page.unwrap();
                assert!(page.len() <= limit as usize);
                let Some(end) = page.last() else { break };
                last = (end.at, end.case_id);
                ids.extend(page.iter().map(|d| d.case_id.as_uuid()));
            }
            assert_eq!(ids, wanted, "pages of {limit}");
        }
        drop(conn);
        db.drop().await;
    }

    /// Every action and every kind of target comes back as the one that was stored.
    #[tokio::test]
    async fn recent_decisions_of_every_kind() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let mut wanted = Vec::new();
        for (number, (action, word)) in [
            (DecisionAction::Approve, "approve"),
            (DecisionAction::Reject, "reject"),
            (DecisionAction::Hide, "hide"),
            (DecisionAction::Restore, "restore"),
            (DecisionAction::Dismiss, "dismiss"),
            (DecisionAction::Takedown, "takedown"),
        ]
        .into_iter()
        .enumerate()
        {
            for (place, target) in [
                TargetRef::Story(StoryId::new()),
                TargetRef::Chapter(ChapterId::new()),
                TargetRef::Comment(CommentId::new()),
                TargetRef::User(UserId::new()),
            ]
            .into_iter()
            .enumerate()
            {
                let case = spam(&mut conn, target, 1).await;
                let change = format!(
                    "state = 'resolved', decision = '{word}', decided_by = '{}',
                     decided_at = '2027-01-15 10:00Z'::timestamptz + {} * interval '1 s'",
                    UserId::new(),
                    number * 4 + place
                );
                set(&mut conn, case, &change).await;
                wanted.push((case, target, action));
            }
        }
        let all = api::recent_decisions(&mut conn, None, 50).await.unwrap();
        let seen: Vec<_> = all
            .iter()
            .map(|d| (d.case_id, d.target, d.action))
            .collect();
        assert_eq!(seen, wanted);
        drop(conn);
        db.drop().await;
    }
}

mod reasons {
    use super::*;

    #[test]
    fn codes_and_texts() {
        for (reason, code, _, text) in REASONS {
            assert_eq!(reason.text(), *text, "{code}");
            assert_eq!(serde_json::to_value(reason).unwrap(), json!(code));
            let read: ReasonCode = serde_json::from_value(json!(code)).unwrap();
            assert_eq!(read, *reason);
        }
        for wrong in ["Spam", "notReady", "", "all"] {
            assert!(serde_json::from_value::<ReasonCode>(json!(wrong)).is_err());
        }
    }

    #[test]
    fn golden_file_of_the_decision() {
        let kind = "moderation.decision_made.v1";
        assert_eq!(events::DecisionMadeV1::KIND, kind);
        let path = support::repo_root().join(format!("backend/contracts/events/{kind}.json"));
        let file =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let file: Value = serde_json::from_str(&file).expect("JSON");
        let id = |last: u8| format!("0193f2a0-0000-7000-8000-00000000000{last}");
        let wanted = json!({"caseId": id(7), "targetType": "story", "targetId": id(1),
                            "action": "reject", "reasonCode": "not_ready",
                            "affectedUserId": id(3)});
        assert_eq!(file, wanted);
        for action in [
            "approve", "reject", "hide", "restore", "dismiss", "takedown",
        ] {
            for reason in [json!("copyright"), Value::Null] {
                let mut data = wanted.clone();
                data["action"] = json!(action);
                data["affectedUserId"] = if reason.is_null() {
                    Value::Null
                } else {
                    json!(id(3))
                };
                data["reasonCode"] = reason;
                let event: events::DecisionMadeV1 = serde_json::from_value(data.clone()).unwrap();
                assert_eq!(serde_json::to_value(&event).unwrap(), data);
            }
        }
        for (field, value) in [("action", json!("delete")), ("caseId", Value::Null)] {
            let mut data = wanted.clone();
            data[field] = value;
            assert!(serde_json::from_value::<events::DecisionMadeV1>(data).is_err());
        }
    }
}
