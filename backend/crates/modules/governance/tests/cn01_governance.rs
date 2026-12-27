//! CN-01 own tests: settings, flags, announcement (acceptance criteria 3-4).

use governance::api::{
    Announcement, Flag, SettingKey, active_announcement, delete_announcement, enabled,
    put_announcement, set_flag, set_setting, setting,
};
use kernel::Timestamp;
use platform::testing::TestDb;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_flags_announcement() {
    let t = TestDb::new().await;
    let mut conn = t.db.pool().acquire().await.unwrap();

    // Seeded defaults.
    let weight: i64 = setting(&mut conn, SettingKey::RankingPrefixFullWeight)
        .await
        .unwrap();
    assert_eq!(weight, 10);
    let prereview: String = setting(&mut conn, SettingKey::ModerationPrereview)
        .await
        .unwrap();
    assert_eq!(prereview, "untrusted");

    // A wrong stored value gives the default (criterion 3). Written directly,
    // bypassing the facade cache by using a key not read yet in this process.
    sqlx::query(
        "update governance.settings set value = '\"banana\"' where key = 'limits.story_title_max'",
    )
    .execute(&mut *conn)
    .await
    .unwrap();
    let title_max: i64 = setting(&mut conn, SettingKey::LimitsStoryTitleMax)
        .await
        .unwrap();
    assert_eq!(title_max, 120);

    // A changed setting is visible at once in this process (criterion 4).
    set_setting(
        &mut conn,
        SettingKey::RankingPrefixFullWeight,
        &json!(25),
        None,
    )
    .await
    .unwrap();
    let weight: i64 = setting(&mut conn, SettingKey::RankingPrefixFullWeight)
        .await
        .unwrap();
    assert_eq!(weight, 25);
    assert!(
        set_setting(
            &mut conn,
            SettingKey::RankingPrefixFullWeight,
            &json!(-1),
            None
        )
        .await
        .is_err()
    );

    // Flags.
    assert!(enabled(&mut conn, Flag::Comments).await.unwrap());
    set_flag(&mut conn, Flag::Comments, false, None)
        .await
        .unwrap();
    assert!(!enabled(&mut conn, Flag::Comments).await.unwrap());

    // Announcement window.
    let now = Timestamp::now();
    assert!(active_announcement(&mut conn, now).await.unwrap().is_none());
    let banner = Announcement {
        text: "Bảo trì đêm nay".to_owned(),
        link: None,
        starts_at: now,
        ends_at: now.add(std::time::Duration::from_secs(3600)),
    };
    put_announcement(&mut conn, &banner, None).await.unwrap();
    let active = active_announcement(&mut conn, now).await.unwrap().unwrap();
    assert_eq!(active.text, "Bảo trì đêm nay");
    delete_announcement(&mut conn).await.unwrap();
    assert!(active_announcement(&mut conn, now).await.unwrap().is_none());
}
