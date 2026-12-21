//! Coder's own tests (M0-04): kill mutants the pack does not cover.
#![cfg(feature = "testing")]

use platform::testing::TestDb;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_db_name_is_prefixed_and_unique() {
    let a = TestDb::new().await;
    let b = TestDb::new().await;
    assert!(a.name().starts_with("vocuc_test_"), "name: {}", a.name());
    assert!(b.name().starts_with("vocuc_test_"), "name: {}", b.name());
    assert_ne!(a.name(), b.name());
}
