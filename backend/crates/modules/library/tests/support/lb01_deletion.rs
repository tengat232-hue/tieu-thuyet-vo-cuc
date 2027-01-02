//! A deleted account leaves nothing behind in the library.
//!
//! PROTECTED: a module branch must not change this file.

use std::sync::Arc;

use identity::api::events::UserDeletedV1;
use kernel::{Event, UserId};
use platform::Ports;
use platform::jobs::JobContext;
use serde_json::json;

use crate::site::{FOUND, Site, modules};

#[tokio::test]
async fn nothing_of_the_user_is_left() {
    let site = Site::new().await;
    let (gone, stays) = (UserId::new(), UserId::new());
    let story = site.story("Rời đi", 2).await;
    for who in [gone, stays] {
        site.put(who, &story, json!({"inReading": true})).await;
        let item = json!({"storyId": story.id, "chapterNumber": 1, "at": "2027-01-01T00:00:00Z"});
        let merge = json!({"items": [item]});
        let answer = site.send(who, "POST", "/me/progress/merge", merge).await;
        assert_eq!(answer.seen(), FOUND);
        let body = json!({"chapterId": story.chapters[0]});
        let answer = site.send(who, "POST", "/me/bookmarks", body).await;
        assert_eq!(answer.seen(), FOUND);
    }
    // Every table of the module with a user, also one that comes later.
    let tables: Vec<String> = sqlx::query_scalar(
        "select format('%I.%I', table_schema, table_name) from information_schema.columns
         where table_schema = 'library' and column_name = 'user_id' order by 1",
    )
    .fetch_all(&site.look)
    .await
    .expect("the tables");
    assert!(tables.len() >= 4, "{tables:?}");
    let rows = async |who: UserId| {
        let mut all = Vec::new();
        for table in &tables {
            let sql = format!("select count(*) from {table} where user_id = '{who}'");
            all.push(site.number(&sql).await);
        }
        all
    };
    let (before, kept) = (rows(gone).await, rows(stays).await);
    assert!(before.iter().all(|n| *n > 0), "{tables:?}: {before:?}");

    let all = modules();
    let listens = all
        .iter()
        .flat_map(|module| module.subscriptions)
        .find(|s| s.event_kind == UserDeletedV1::KIND)
        .expect("the library listens");
    let job = all
        .iter()
        .flat_map(|module| module.jobs)
        .find(|job| job.kind == listens.handler_kind)
        .expect("the job");
    for run in 1..=2 {
        let context = JobContext {
            db: site.state.db.clone(),
            clock: site.clock.clone(),
            job_id: run,
            attempt: 1,
            ports: Arc::new(Ports::default()),
            registry: site.state.registry.clone(),
        };
        let done = (job.handler)(context, json!({"data": {"userId": gone}})).await;
        assert!(done.is_ok(), "run {run}");
        assert_eq!(rows(gone).await, vec![0; tables.len()], "run {run}");
        assert_eq!(rows(stays).await, kept, "run {run}");
    }
}
