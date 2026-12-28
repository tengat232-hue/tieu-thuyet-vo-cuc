//! Acceptance tests for CN-01 (audit log, rights of the database roles).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn01_support.rs"]
mod support;

use governance::api::{AuditEntry, recent, record};
use kernel::{Actor, Capability, CapabilitySet, Ctx, RequestId, RoleKey, Timestamp, UserId};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use support::{ProductionDb, refused, run};
use uuid::Uuid;

const NOW: &str = "2027-01-15T10:00:00Z";

fn entry(actor: UserId, action: &'static str, before: Value, after: Value) -> AuditEntry {
    AuditEntry {
        ctx: Ctx {
            actor: Actor::User {
                id: actor,
                roles: vec![RoleKey("admin".to_owned())],
                capabilities: [Capability::SettingsManage]
                    .into_iter()
                    .collect::<CapabilitySet>(),
                verified: true,
                mfa_at: None,
                is_owner: false,
            },
            request_id: RequestId("acc-request-1".to_owned()),
            now: now(),
        },
        action,
        target_type: "setting",
        target_id: "ranking.prefix_full_weight".to_owned(),
        before: Some(before),
        after: Some(after),
        reason: Some("Thử nghiệm".to_owned()),
        ip_prefix: Some("203.0.113.0/24".to_owned()),
    }
}

fn now() -> Timestamp {
    serde_json::from_value(json!(NOW)).expect("a time")
}

async fn change(conn: &mut PgConnection, value: i32) {
    sqlx::query(
        "insert into governance.settings (key, value) values ('ranking.prefix_full_weight', $1)
         on conflict (key) do update set value = excluded.value",
    )
    .bind(json!(value))
    .execute(conn)
    .await
    .unwrap();
}

/// The value of the setting, and the number of audit rows.
async fn state(conn: &mut PgConnection) -> (Option<Value>, i64) {
    let value = sqlx::query_scalar(
        "select value from governance.settings where key = 'ranking.prefix_full_weight'",
    )
    .fetch_optional(&mut *conn)
    .await
    .unwrap();
    let rows = sqlx::query_scalar("select count(*) from governance.audit_log")
        .fetch_one(conn)
        .await
        .unwrap();
    (value, rows)
}

async fn readonly_sees_nothing_new(db: &ProductionDb) {
    let mut reader = db.connect("vocuc_readonly").await;
    // It works at all: the tables of the first release stay readable.
    run(&mut reader, "select count(*) from catalog.stories").await;

    let tables: Vec<String> = sqlx::query_scalar(
        "select format('%I.%I', schemaname, tablename) from pg_tables
         where schemaname in ('identity', 'governance') order by 1",
    )
    .fetch_all(&mut reader)
    .await
    .unwrap();
    for needed in [
        "governance.announcements",
        "governance.audit_log",
        "governance.feature_flags",
        "governance.settings",
        "identity.credentials",
        "identity.email_tokens",
        "identity.role_capabilities",
        "identity.roles",
        "identity.security_events",
        "identity.sessions",
        "identity.user_roles",
        "identity.users",
    ] {
        assert!(tables.iter().any(|t| t == needed), "{needed} in {tables:?}");
    }
    for table in &tables {
        // `select 1` needs a right on any one column, so a grant on one column shows too.
        refused(&mut reader, &format!("select 1 from {table}")).await;
    }

    // Tables of later migrations: nothing without a grant, wherever they are.
    let mut migrator = db.connect("vocuc_migrator").await;
    for schema in ["identity", "catalog", "library", "notify"] {
        run(
            &mut migrator,
            &format!("create table {schema}.acc_later (id int)"),
        )
        .await;
        refused(&mut reader, &format!("select 1 from {schema}.acc_later")).await;
    }
    run(
        &mut migrator,
        "grant select on catalog.acc_later to vocuc_readonly",
    )
    .await;
    run(&mut reader, "select 1 from catalog.acc_later").await;
    // The application keeps its rights on new tables.
    let mut app = db.connect("vocuc_app").await;
    run(&mut app, "insert into library.acc_later values (1)").await;
}

mod audit {
    use super::*;

    #[tokio::test]
    async fn append_only() {
        // A database that existed before, as on the server.
        let old = ProductionDb::stopped_at(10).await;
        let applied = old.migrate().await;
        for number in [12, 13, 14] {
            assert!(applied.contains(&number), "{number} in {applied:?}");
        }
        readonly_sees_nothing_new(&old).await;
        old.drop().await;

        let db = ProductionDb::new().await;
        readonly_sees_nothing_new(&db).await;

        // The change and its row: both or neither.
        let mut conn = db.connect("vocuc_app").await;
        let actor = UserId::new();
        change(&mut conn, 10).await;
        let mut tx = conn.begin().await.unwrap();
        change(&mut tx, 20).await;
        record(
            &mut tx,
            entry(actor, "settings.changed", json!(10), json!(20)),
        )
        .await
        .unwrap();
        assert_eq!(state(&mut tx).await, (Some(json!(20)), 1));
        tx.rollback().await.unwrap();
        assert_eq!(state(&mut conn).await, (Some(json!(10)), 0));
        let mut tx = conn.begin().await.unwrap();
        change(&mut tx, 20).await;
        record(
            &mut tx,
            entry(actor, "settings.changed", json!(10), json!(20)),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(state(&mut conn).await, (Some(json!(20)), 1));

        type Row = (
            Uuid,
            String,
            String,
            String,
            Value,
            Value,
            String,
            String,
            String,
        );
        let row: Row = sqlx::query_as(
            "select actor_id, action, target_type, target_id::text, before, after, reason,
                    request_id::text, to_char(at at time zone 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             from governance.audit_log",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                actor.as_uuid(),
                "settings.changed".to_owned(),
                "setting".to_owned(),
                "ranking.prefix_full_weight".to_owned(),
                json!(10),
                json!(20),
                "Thử nghiệm".to_owned(),
                "acc-request-1".to_owned(),
                NOW.to_owned(),
            )
        );
        let snapshot: String =
            sqlx::query_scalar("select actor_capabilities::text from governance.audit_log")
                .fetch_one(&mut conn)
                .await
                .unwrap();
        assert!(snapshot.contains("settings.manage"), "{snapshot}");
        assert!(!snapshot.contains("user.ban"), "{snapshot}");

        // No address of a person, however deep it is hidden. Everything else stays.
        let person = json!({
            "email": "lan.moi@example.com",
            "title": "Mộc Lan @dung",
            "list": [{"to": "An <AN+x@Mail.Example.COM>"}, 7, null, true],
        });
        record(
            &mut conn,
            entry(actor, "acc.person", person.clone(), json!([person])),
        )
        .await
        .unwrap();
        let kept: String = sqlx::query_scalar(
            "select before::text || after::text from governance.audit_log where action = 'acc.person'",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert!(!kept.to_lowercase().contains("example.com"), "{kept}");
        assert_eq!(kept.matches("Mộc Lan @dung").count(), 2, "{kept}");
        assert_eq!(kept.matches("[removed]").count(), 4, "{kept}");

        // The facade: the newest rows, or those after a number; the newest always last.
        let rows = recent(&mut conn, None, 10).await.unwrap();
        let actions: Vec<&str> = rows.iter().map(|r| r.action.as_str()).collect();
        assert_eq!(actions, ["settings.changed", "acc.person"]);
        for (after, limit, expected) in [
            (None, 1, vec![rows[1].id]),
            (Some(0), 1, vec![rows[0].id]),
            (Some(rows[0].id), 10, vec![rows[1].id]),
            (Some(rows[1].id), 10, vec![]),
        ] {
            let got = recent(&mut conn, after, limit).await.unwrap();
            let ids: Vec<i64> = got.iter().map(|r| r.id).collect();
            assert_eq!(ids, expected, "after {after:?}, at most {limit}");
        }

        // Nobody can take a row back, neither here nor in the security events.
        let before = state(&mut conn).await;
        for table in ["governance.audit_log", "identity.security_events"] {
            run(&mut conn, &format!("select count(*) from {table}")).await;
            for sql in [
                format!("update {table} set at = now()"),
                format!("delete from {table}"),
                format!("truncate {table}"),
            ] {
                refused(&mut conn, &sql).await;
            }
        }
        assert_eq!(state(&mut conn).await, before);
        drop(conn);
        db.drop().await;
    }
}
