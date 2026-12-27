//! Acceptance tests for CN-01 (roles and capabilities).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "support/cn01_support.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet};

use kernel::{Capability, CapabilitySet, UserId};
use sqlx::PgConnection;
use support::{ProductionDb, Statements, user};

/// DOMAIN section 4, row by row: who has it.
const TABLE: &[(&[&str], &[&str])] = &[
    (
        &[
            "library.manage",
            "comment.create",
            "rating.create",
            "report.create",
            "author.profile.create",
        ],
        &[
            "reader",
            "author",
            "staff-moderation",
            "staff-support",
            "admin",
        ],
    ),
    (
        &[
            "story.create",
            "story.manage.own",
            "chapter.manage.own",
            "media.upload",
            "comment.hide.own_story",
            "comment.reply.as_author",
        ],
        &["author", "admin"],
    ),
    (
        &[
            "moderation.queue.view",
            "story.review",
            "chapter.review",
            "story.hide.any",
            "chapter.hide.any",
            "comment.hide.any",
        ],
        &["staff-moderation", "admin"],
    ),
    (
        &["user.view", "user.suspend"],
        &["staff-moderation", "staff-support", "admin"],
    ),
    (
        &[
            "content.takedown",
            "user.ban",
            "user.roles.assign",
            "role.manage",
            "settings.manage",
            "flags.manage",
            "ranking.manage",
            "announcement.manage",
            "audit.view",
            "admin.dashboard.view",
        ],
        &["admin"],
    ),
];

/// Role, and whether it is a system role. `staff` alone gives nothing: a staff account
/// has its rights from the bundles.
const ROLES: &[(&str, bool)] = &[
    ("admin", true),
    ("author", true),
    ("reader", true),
    ("staff", true),
    ("staff-moderation", false),
    ("staff-support", false),
];

fn of_role(role: &str) -> BTreeSet<&'static str> {
    TABLE
        .iter()
        .filter(|(_, roles)| roles.contains(&role))
        .flat_map(|(capabilities, _)| capabilities.iter().copied())
        .collect()
}

fn set(names: &BTreeSet<&str>) -> CapabilitySet {
    names
        .iter()
        .map(|n| n.parse::<Capability>().expect("a known capability"))
        .collect()
}

async fn give(conn: &mut PgConnection, id: UserId, roles: &[&str]) {
    for role in roles {
        let rows = sqlx::query(
            "insert into identity.user_roles (user_id, role_id)
             select $1, r.id from identity.roles r where r.key = $2",
        )
        .bind(id)
        .bind(*role)
        .execute(&mut *conn)
        .await
        .unwrap()
        .rows_affected();
        assert_eq!(rows, 1, "{role}");
    }
}

mod roles {
    use super::*;

    #[tokio::test]
    async fn seed_equals_domain_table() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;

        // The table of this test names every capability once, except the owner's.
        let mut named: Vec<&str> = TABLE.iter().flat_map(|(c, _)| c.iter().copied()).collect();
        named.push("owner.transfer");
        named.sort_unstable();
        let mut known: Vec<&str> = Capability::ALL.iter().map(Capability::as_str).collect();
        known.sort_unstable();
        assert_eq!(named, known);

        // Equal in both directions: nothing missing, nothing extra.
        let seeded: Vec<(String, bool)> = sqlx::query_as(
            "select key::text, is_system from identity.roles order by key::text collate \"C\"",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        let expected: Vec<(String, bool)> =
            ROLES.iter().map(|(k, s)| ((*k).to_owned(), *s)).collect();
        assert_eq!(seeded, expected);
        let rows: Vec<(String, String)> = sqlx::query_as(
            "select r.key::text, c.capability from identity.role_capabilities c
             join identity.roles r on r.id = c.role_id",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        let mut in_database: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (role, capability) in &rows {
            in_database.entry(role).or_default().insert(capability);
        }
        for (role, _) in ROLES {
            let got = in_database.remove(role).unwrap_or_default();
            assert_eq!(got, of_role(role), "{role}");
        }
        assert!(in_database.is_empty(), "{in_database:?}");

        // A user has the union of the roles, from one query.
        let people: &[(&str, &[&str])] = &[
            ("binh", &["reader"]),
            ("chi", &["reader", "author"]),
            ("ha", &["staff", "staff-moderation"]),
            ("khoa", &["staff", "staff-support"]),
            ("both", &["staff", "staff-moderation", "staff-support"]),
            ("mix", &["author", "staff", "staff-support"]),
            ("new_staff", &["staff"]),
            ("phuc", &["admin"]),
            ("nobody", &[]),
        ];
        let mut ids = Vec::new();
        for (handle, roles) in people {
            let id = user(&mut conn, handle).await;
            give(&mut conn, id, roles).await;
            ids.push(id);
        }
        let an = user(&mut conn, "an").await;
        give(&mut conn, an, &["admin"]).await;
        sqlx::query("update identity.users set is_owner = true where id = $1")
            .bind(an)
            .execute(&mut conn)
            .await
            .unwrap();

        let statements = Statements::count(&mut conn).await;
        for ((handle, roles), id) in people.iter().zip(&ids) {
            let union: BTreeSet<&str> = roles.iter().flat_map(|r| of_role(r)).collect();
            let got = identity::api::capabilities(&mut conn, *id).await.unwrap();
            assert_eq!(statements.taken(), 1, "{handle}: queries");
            assert_eq!(got, set(&union), "{handle}");
        }
        let got = identity::api::capabilities(&mut conn, an).await.unwrap();
        let all: CapabilitySet = Capability::ALL.iter().copied().collect();
        assert_eq!(got, all, "the owner has every capability");
        let unknown = identity::api::capabilities(&mut conn, UserId::new()).await;
        assert_eq!(unknown.unwrap(), CapabilitySet::default());
        drop(statements);

        // The database itself refuses a second owner, on both ways to one.
        let phuc = ids[7];
        for sql in [
            "update identity.users set is_owner = true where id = $1",
            "insert into identity.users (id, handle, email, display_name, status, is_owner)
             select gen_random_uuid(), 'second', 'second@example.com', 'x', 'active', true
             from identity.users where id = $1",
        ] {
            let error = sqlx::query(sql)
                .bind(phuc)
                .execute(&mut conn)
                .await
                .expect_err("a second owner");
            let code = error.as_database_error().and_then(|d| d.code());
            assert_eq!(code.as_deref(), Some("23505"), "{error}");
        }
        let owners: Vec<UserId> =
            sqlx::query_scalar("select id from identity.users where is_owner")
                .fetch_all(&mut conn)
                .await
                .unwrap();
        assert_eq!(owners, [an]);
        drop(conn);
        db.drop().await;
    }
}
