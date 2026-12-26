//! Acceptance tests for CN-01 (who may use which picture).
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` with a role that may create roles and databases.
#![allow(clippy::pedantic)]

#[path = "../../governance/tests/support/cn01_support.rs"]
mod support;

use kernel::{AppError, MediaId, StoryId, UserId};
use media::api::{self, MediaPurpose, OwnerKind, OwnerRef};
use sqlx::PgConnection;
use support::{ProductionDb, user};

async fn picture(
    conn: &mut PgConnection,
    owner: UserId,
    purpose: &str,
    state: &str,
    hash: u8,
) -> MediaId {
    let id = MediaId::new();
    sqlx::query(
        "insert into media.media (id, owner_id, purpose, state, sha256) values ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(owner)
    .bind(purpose)
    .bind(state)
    .bind(vec![hash; 32])
    .execute(conn)
    .await
    .unwrap_or_else(|e| panic!("insert a picture: {e}"));
    id
}

fn story() -> OwnerRef {
    OwnerRef {
        kind: OwnerKind::Story,
        id: StoryId::new().as_uuid(),
    }
}

/// Everything the module has stored, as text.
async fn stored(conn: &mut PgConnection) -> String {
    sqlx::query_scalar(
        "select concat((select string_agg(m::text, '|' order by m.id) from media.media m), '#',
                       (select string_agg(r::text, '|' order by r::text) from media.media_refs r), '#',
                       (select string_agg(b::text, '|' order by b::text) from media.blocked_hashes b))",
    )
    .fetch_one(conn)
    .await
    .unwrap()
}

async fn uses(conn: &mut PgConnection, id: MediaId) -> i64 {
    sqlx::query_scalar("select count(*) from media.media_refs where media_id = $1")
        .bind(id)
        .fetch_one(conn)
        .await
        .unwrap()
}

/// What a caller can see of an error.
fn seen(error: &AppError) -> (u16, &'static str, String, String) {
    let fields = format!("{:?}", error.fields);
    (error.status, error.code, fields, error.to_string())
}

/// The attempt is refused and changes nothing.
async fn refused(
    conn: &mut PgConnection,
    id: MediaId,
    who: UserId,
) -> (u16, &'static str, String, String) {
    let before = stored(conn).await;
    let error = api::attach(conn, id, who, MediaPurpose::Cover, story())
        .await
        .expect_err("must be refused");
    assert_eq!(stored(conn).await, before, "something changed");
    seen(&error)
}

mod attach {
    use super::*;

    #[tokio::test]
    async fn only_own() {
        let db = ProductionDb::new().await;
        let mut conn = db.connect("vocuc_app").await;
        let (chi, dung) = (user(&mut conn, "chi").await, user(&mut conn, "dung").await);
        let ready = picture(&mut conn, chi, "cover", "ready", 1).await;
        let processing = picture(&mut conn, chi, "cover", "processing", 2).await;
        let failed = picture(&mut conn, chi, "cover", "failed", 3).await;
        let face = picture(&mut conn, chi, "avatar", "ready", 4).await;

        // The owner may, while the picture is being made and afterwards; twice is once.
        for id in [ready, processing] {
            let (a, b) = (story(), story());
            for target in [&a, &a, &b] {
                api::attach(&mut conn, id, chi, MediaPurpose::Cover, target.clone())
                    .await
                    .expect("her own picture");
            }
            assert_eq!(uses(&mut conn, id).await, 2);
            for left in [1, 1] {
                api::detach(&mut conn, id, a.clone()).await.expect("detach");
                assert_eq!(uses(&mut conn, id).await, left);
            }
            api::detach(&mut conn, id, b).await.expect("detach");
            assert_eq!(uses(&mut conn, id).await, 0);
        }

        // A failed one, or one for another purpose, cannot be used.
        let not_ready = refused(&mut conn, failed, chi).await;
        assert_eq!((not_ready.0, not_ready.1), (422, "media.not_ready"));
        refused(&mut conn, face, chi).await;

        // Somebody else's picture looks exactly like one that does not exist, in every state.
        let unknown = refused(&mut conn, MediaId::new(), dung).await;
        assert_eq!((unknown.0, unknown.1), (404, "media.not_found"));
        for id in [ready, processing, failed, face] {
            assert_eq!(refused(&mut conn, id, dung).await, unknown);
        }

        // A blocked picture is refused by its content, whoever uploaded it (#304).
        let copy = picture(&mut conn, dung, "cover", "ready", 1).await;
        let (a, b) = (story(), story());
        for (id, who, target) in [(ready, chi, &a), (copy, dung, &b)] {
            api::attach(&mut conn, id, who, MediaPurpose::Cover, target.clone())
                .await
                .expect("not blocked yet");
        }
        let mut everybody = vec![a.id, b.id];
        everybody.sort_unstable();
        let mut after_first = None;
        for _ in 0..2 {
            let mut users: Vec<_> = api::block(&mut conn, ready).await.expect("block");
            assert!(users.iter().all(|u| u.kind == OwnerKind::Story));
            users.sort_unstable_by_key(|u| u.id);
            let ids: Vec<_> = users.iter().map(|u| u.id).collect();
            assert_eq!(ids, everybody, "everybody who uses the picture");
            let now = stored(&mut conn).await;
            assert_eq!(after_first.get_or_insert(now.clone()), &now, "block twice");
        }
        for (id, who) in [(ready, chi), (copy, dung)] {
            let blocked = refused(&mut conn, id, who).await;
            assert_eq!((blocked.0, blocked.1), (422, "media.blocked"));
        }
        assert_eq!(refused(&mut conn, ready, dung).await, unknown);
        for _ in 0..2 {
            api::unblock(&mut conn, copy).await.expect("unblock");
        }
        api::attach(&mut conn, ready, chi, MediaPurpose::Cover, story())
            .await
            .expect("no longer blocked");
        drop(conn);
        db.drop().await;
    }
}
