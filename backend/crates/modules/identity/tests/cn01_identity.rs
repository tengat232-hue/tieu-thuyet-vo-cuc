//! CN-01 own tests: public names, active check, granting roles (criterion 7).

use identity::api::{
    SanctionKind, SessionToken, SystemRole, actor_from_session, apply_sanction, grant_role,
    is_active, lift_sanction, users_public,
};
use kernel::{Actor, CapabilitySet, Ctx, RequestId, SystemClock, Timestamp, UserId};
use platform::testing::TestDb;
use platform::{AppState, Config, Ports, Registry};
use std::collections::HashMap;
use std::sync::Arc;

fn ctx() -> Ctx {
    Ctx {
        actor: Actor::Guest { device: None },
        request_id: RequestId("cn01-test".to_owned()),
        now: Timestamp::now(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_names_and_roles() {
    let t = TestDb::new().await;
    let mut conn = t.db.pool().acquire().await.unwrap();

    let mut ids = Vec::new();
    for n in 0..100 {
        let id = UserId::new();
        sqlx::query(
            "insert into identity.users (id, handle, email, display_name, status)
             values ($1, $2, $3, $4, 'active')",
        )
        .bind(id.as_uuid())
        .bind(format!("user{n}"))
        .bind(format!("user{n}@example.com"))
        .bind(format!("Người {n}"))
        .execute(&mut *conn)
        .await
        .unwrap();
        ids.push(id);
    }
    // One deleted account.
    sqlx::query("update identity.users set status = 'deleted' where id = $1")
        .bind(ids[3].as_uuid())
        .execute(&mut *conn)
        .await
        .unwrap();

    let public = users_public(&mut conn, &ids).await.unwrap();
    assert_eq!(public.len(), 100);
    assert_eq!(public[0].handle, "user0");
    assert_eq!(public[3].display_name, "Tài khoản đã xóa");
    assert!(public[3].avatar_media_id.is_none());

    assert!(is_active(&mut conn, ids[0]).await.unwrap());
    assert!(!is_active(&mut conn, ids[3]).await.unwrap());
    assert!(!is_active(&mut conn, UserId::new()).await.unwrap());

    // Granting twice is once; an unknown user is an error.
    grant_role(&mut conn, &ctx(), ids[0], SystemRole::Author)
        .await
        .unwrap();
    grant_role(&mut conn, &ctx(), ids[0], SystemRole::Author)
        .await
        .unwrap();
    let count: i64 =
        sqlx::query_scalar("select count(*) from identity.user_roles where user_id = $1")
            .bind(ids[0].as_uuid())
            .fetch_one(&mut *conn)
            .await
            .unwrap();
    assert_eq!(count, 1);
    assert!(
        grant_role(&mut conn, &ctx(), UserId::new(), SystemRole::Reader)
            .await
            .is_err()
    );
    let _ = CapabilitySet::default();
}

/// Declared here, built by ID-01/ID-03: sanctions and session lookup answer
/// `server.not_built`, never a silent success.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declared_facades_answer_not_built() {
    let t = TestDb::new().await;
    let mut conn = t.db.pool().acquire().await.unwrap();
    let user = UserId::new();
    let err = apply_sanction(&mut conn, &ctx(), user, SanctionKind::Ban, None)
        .await
        .unwrap_err();
    assert_eq!((err.status, err.code), (501, "server.not_built"));
    let err = lift_sanction(&mut conn, &ctx(), user).await.unwrap_err();
    assert_eq!((err.status, err.code), (501, "server.not_built"));

    let settings = HashMap::from([
        (
            "VOCUC_DATABASE_URL".to_owned(),
            "postgres://app@127.0.0.1:1/vocuc".to_owned(),
        ),
        (
            "VOCUC_PUBLIC_ORIGIN".to_owned(),
            "https://example.com".to_owned(),
        ),
        ("VOCUC_COOKIE_KEY".to_owned(), "01".repeat(32)),
        ("VOCUC_MFA_KEY".to_owned(), "02".repeat(32)),
    ]);
    let state = AppState {
        db: t.db.clone(),
        ports: Arc::new(Ports::default()),
        config: Arc::new(Config::from_map(&settings).expect("valid test config")),
        clock: Arc::new(SystemClock),
        registry: Arc::new(Registry::build(&[]).expect("empty registry")),
    };
    let err = actor_from_session(&state, &SessionToken("x".to_owned()))
        .await
        .unwrap_err();
    assert_eq!((err.status, err.code), (501, "server.not_built"));
}
