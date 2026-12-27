//! CN-01 own tests: variants for many ids (criterion 9), declared import.

use kernel::{MediaId, StoryId, UserId};
use media::api::{
    ImportKind, MediaPurpose, OwnerKind, OwnerRef, attach, detach, parse_import, variants,
};
use platform::testing::TestDb;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn variants_and_attach_twice() {
    let t = TestDb::new().await;
    let mut conn = t.db.pool().acquire().await.unwrap();
    let owner = UserId::new();

    let mut ids = Vec::new();
    for n in 0..50_u8 {
        let id = MediaId::new();
        sqlx::query(
            "insert into media.media (id, owner_id, purpose, state, sha256, dominant_rgb)
             values ($1, $2, 'cover', 'ready', $3, $4)",
        )
        .bind(id.as_uuid())
        .bind(owner.as_uuid())
        .bind(vec![n; 32])
        .bind(vec![0x0b_u8, 0x5a, 0x68])
        .execute(&mut *conn)
        .await
        .unwrap();
        ids.push(id);
    }
    let got = variants(&mut conn, &ids).await.unwrap();
    assert_eq!(got.len(), 50);
    assert_eq!(got[0].id, ids[0]);
    assert!(got[0].s.as_deref().unwrap().ends_with("/s.webp"));
    assert_eq!(got[0].dominant_color.as_deref(), Some("#0b5a68"));

    // Attach and detach twice change nothing (criterion 10).
    let target = OwnerRef {
        kind: OwnerKind::Story,
        id: StoryId::new().as_uuid(),
    };
    for _ in 0..2 {
        attach(
            &mut conn,
            ids[0],
            owner,
            MediaPurpose::Cover,
            target.clone(),
        )
        .await
        .unwrap();
    }
    let uses: i64 = sqlx::query_scalar("select count(*) from media.media_refs where media_id = $1")
        .bind(ids[0].as_uuid())
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(uses, 1);
    for _ in 0..2 {
        detach(&mut conn, ids[0], target.clone()).await.unwrap();
    }

    // Declared, not built.
    let error = parse_import(ImportKind::Text, b"hello").unwrap_err();
    assert_eq!((error.status, error.code), (501, "server.not_built"));
}
