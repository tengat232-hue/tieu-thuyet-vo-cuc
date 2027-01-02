//! Acceptance tests for CT-05: `GET /search`.
//!
//! PROTECTED: a module branch must not change this file.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::site::{PUBLIC_30, Site, Statements, escaped, get, run, until_waiting, waiting};

fn ids(page: &Value) -> Vec<Uuid> {
    let items = page["items"].as_array().unwrap_or_else(|| panic!("{page}"));
    let id = |item: &Value| {
        let id = item["story"]["id"].as_str().expect("id");
        id.parse().expect("a UUID")
    };
    items.iter().map(id).collect()
}

#[tokio::test]
async fn one_cache_key() {
    let site = Site::new().await;
    let old = site.stories(&[("Kiếm Tôn", 5), ("Kiếm Tông", 9)]).await;
    site.refresh().await;
    // The list of known words is read now.
    site.ok("/search?q=qqqq").await;
    let decomposed = "Kie\u{302}\u{301}m To\u{302}n";
    let spellings = [
        "kiem ton",
        "Kiếm Tôn",
        " KIEM  TON ",
        decomposed,
        "kiem, ton!",
    ];
    let paths = spellings.map(|q| format!("/search?q={}", escaped(q)));

    let statements = Statements::listen();
    let first = site.get(&paths[0]).await;
    let one = statements.taken();
    assert!(one > 0, "no statement is reported");
    assert_eq!((first.status, &*first.cache), (200, PUBLIC_30));
    assert_eq!(ids(&first.json()), [old[0], old[1]], "the exact title first");
    for path in &paths {
        assert_eq!(site.get(path).await, first, "{path}");
    }
    assert_eq!(statements.taken(), 0, "an answer that is there is used");

    // In the next window all at once: still one load.
    site.later(30);
    let mut all = JoinSet::new();
    for path in paths.clone() {
        all.spawn(get(site.app.clone(), path));
    }
    for answer in all.join_all().await {
        assert_eq!(answer, first);
    }
    assert_eq!(statements.taken(), one, "one load for all spellings");

    // The answer is kept for 30 seconds, not longer.
    let new = site.stories(&[("Kiếm Tôn", 100)]).await;
    site.refresh().await;
    site.later(29);
    assert_eq!(site.get(&paths[1]).await, first);
    site.later(1);
    assert_eq!(ids(&site.ok(&paths[2]).await)[0], new[0]);

    // What changes the answer has an entry of its own.
    let path = "/search?q=kiem+ton";
    for (more, count) in [
        ("&limit=1", 1),
        ("&limit=2", 2),
        ("&progress=hiatus", 0),
        ("", 3),
    ] {
        let page = site.ok(&format!("{path}{more}")).await;
        assert_eq!(ids(&page).len(), count, "{more}");
    }
    let by_reads = site.ok(&format!("{path}&sort=new&genre=khong-co")).await;
    assert_eq!(by_reads, json!({"items": [], "didYouMean": null, "nextCursor": null}));
}

#[tokio::test]
async fn four_at_once() {
    let site = Site::new().await;
    let made = site.stories(&[("Kiếm Tôn", 5)]).await;
    site.refresh().await;
    let cached = site.ok("/search?q=ton").await;
    let mut lock = site.own_conn().await;
    let mut watch = site.own_conn().await;
    let hold = "begin; lock table catalog.story_search in access exclusive mode";
    run(&mut lock, hold).await;
    let mut slow = JoinSet::new();
    for q in ["kiem", "kiem t", "kiem to", "kiem ton"] {
        let path = format!("/search?q={}", escaped(q));
        slow.spawn(get(site.app.clone(), path));
    }
    until_waiting(&mut watch, 4).await;
    // Every attempt is refused and waits for 300 ms; a slow machine gets three attempts
    // to show that it does not wait much longer.
    let mut fastest = Duration::MAX;
    for q in ["moc", "moc l", "moc la"] {
        let start = Instant::now();
        let refused = site.get(&format!("/search?q={}", escaped(q))).await;
        let time = start.elapsed();
        assert_eq!(refused.status, 503, "{refused:?}");
        assert_eq!(refused.json()["error"]["code"], "server.busy");
        assert_eq!(refused.retry_after, "1");
        assert!(!refused.cache.contains("public"), "{refused:?}");
        assert!(time >= Duration::from_millis(290), "refused after {time:?}");
        fastest = fastest.min(time);
    }
    assert!(fastest < Duration::from_millis(600), "{fastest:?}");
    assert_eq!(waiting(&mut watch).await, 4, "only four searches at once");
    // What needs no search is answered meanwhile.
    assert_eq!(site.ok("/search?q=TON").await, cached);
    assert_eq!(site.ok("/search?q=%26%7C").await["items"], json!([]));
    run(&mut lock, "rollback").await;
    for answer in slow.join_all().await {
        assert_eq!(answer.status, 200, "{answer:?}");
        assert_eq!(ids(&answer.json()), made);
    }
    // The refusal is not kept, and the places are free again.
    assert_eq!(ids(&site.ok("/search?q=moc").await), made);
}

#[tokio::test]
async fn marks_fit_the_title() {
    let site = Site::new().await;
    let decomposed = "Kie\u{302}\u{301}m To\u{302}n";
    let titles = [
        ("😀 <b>Kiếm</b> Tôn", json!([[5, 4], [14, 3]])),
        (decomposed, json!([[0, 6], [7, 4]])),
        ("Tôn-Tông: KIẾM", json!([[0, 3], [4, 4], [10, 4]])),
        ("Kiếm Khách Đến Tới", json!([[0, 4], [15, 3]])),
    ];
    let stories = titles.each_ref().map(|(title, _)| (*title, 1));
    site.stories(&stories).await;
    site.refresh().await;
    let page = site.ok("/search?q=to+kiem").await;
    assert_eq!(page["items"], json!([]), "only the last word is a beginning");
    let page = site.ok("/search?q=Kiem+t%C3%B4").await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), titles.len());
    let marks = |item: &Value| -> Value {
        let marks = item["marks"].as_array().unwrap().iter();
        marks.map(|m| json!([m["start"], m["length"]])).collect()
    };
    for (title, expected) in &titles {
        let item = items.iter().find(|item| item["story"]["title"] == *title);
        let item = item.unwrap_or_else(|| panic!("{title:?} is not found"));
        assert_eq!(marks(item), *expected, "{title:?}");
    }
    assert_eq!(page["didYouMean"], Value::Null);

    // Found by the pen name: nothing to mark.
    let page = site.ok("/search?q=moc+lan").await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    assert!(items.iter().all(|item| item["marks"] == json!([])), "{page}");

    // A corrected story has the marks of its own correction, and only whole words.
    let page = site.ok("/search?q=khachh+denn").await;
    assert_eq!(page["items"], json!([]), "two errors");
    let page = site.ok("/search?q=kiem+tonh").await;
    assert_eq!(page["didYouMean"], "kiem ton");
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "{page}");
    for (title, expected) in [
        (titles[0].0, json!([[5, 4], [14, 3]])),
        // "Tông" stands nearer to "KIẾM" than "Tôn", so "kiem tong" found this one.
        (titles[2].0, json!([[4, 4], [10, 4]])),
    ] {
        let item = items.iter().find(|item| item["story"]["title"] == title);
        assert_eq!(marks(item.expect("found")), expected, "{title:?}");
    }
}

#[tokio::test]
async fn pages_to_the_end() {
    let site = Site::new().await;
    let titles: Vec<String> = (0..45).map(|n| format!("Kiếm {n}")).collect();
    let titles: Vec<(&str, i64)> = titles.iter().map(|t| (t.as_str(), 3)).collect();
    let mut all = site.stories(&titles).await;
    site.refresh().await;
    // Equal in everything: the id decides, the newest first.
    all.reverse();
    let (mut read, mut cursor, mut sizes) = (Vec::new(), String::new(), Vec::new());
    loop {
        let page = site.ok(&format!("/search?q=kiem{cursor}")).await;
        sizes.push(ids(&page).len());
        read.extend(ids(&page));
        let Some(next) = page["nextCursor"].as_str() else {
            break;
        };
        cursor = format!("&cursor={}", escaped(next));
        // The second page is asked for much later, with the same order.
        site.later(3_000);
        assert!(sizes.len() < 10, "pages without an end");
    }
    assert_eq!(sizes, [20, 20, 5]);
    assert_eq!(read, all);
    let card = &site.ok("/search?q=kiem+7").await["items"][0]["story"];
    assert_eq!(card["title"], "Kiếm 7");
    assert_eq!((&card["totalReads"], &card["cover"]), (&json!(3), &Value::Null));
}

#[tokio::test]
async fn parameters() {
    let site = Site::new().await;
    site.stories(&[("Kiếm Tôn", 5), ("Kiếm Tông", 9)]).await;
    site.refresh().await;
    let long = "a".repeat(101);
    let long = format!("q={long}&sort=best&progress=x&limit=51");
    for (query, fields) in [
        ("", json!({"q": "required"})),
        ("q=", json!({"q": "required"})),
        ("q=+%09%0A", json!({"q": "required"})),
        ("q=a+b+c+d+e+f+g+h+i", json!({"q": "too_many_words"})),
        ("q=kiem&limit=0", json!({"limit": "too_small"})),
        ("q=kiem&limit=51", json!({"limit": "too_large"})),
        ("q=kiem&limit=%2B7", json!({"limit": "invalid"})),
        ("q=kiem&sort=relevance", json!({"sort": "invalid"})),
        (
            long.as_str(),
            json!({"limit": "too_large", "progress": "invalid", "q": "too_long",
                "sort": "invalid"}),
        ),
    ] {
        let answer = site.get(&format!("/search?{query}")).await;
        assert_eq!(answer.status, 422, "{query}: {answer:?}");
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "catalog.bad_filter", "{query}");
        assert_eq!(error["fields"], fields, "{query}");
    }
    let answer = site.get("/search?q=kiem&cursor=abc").await;
    assert_eq!(answer.status, 422);
    assert_eq!(answer.json()["error"]["code"], "pagination.bad_cursor");
    for query in [
        "q=%FF%FE",
        "q=%00",
        "q=%26%7C%21%3A%2A%27",
        "q=%F0%9F%98%80&genre=%00&cursor",
        "q=xqz&genre=%27%22%00&limit=50",
        "q=%CC%81",
        "q=%E2%80%AE",
    ] {
        let answer = site.get(&format!("/search?{query}")).await;
        assert!([200, 422].contains(&answer.status), "{query}: {answer:?}");
    }
    // Without `sort` the best match comes first, with it the order of the lists.
    let titles = async |query: &str| -> Vec<Value> {
        let page = site.ok(&format!("/search?{query}")).await;
        let items = page["items"].as_array().unwrap().clone();
        items.iter().map(|i| i["story"]["title"].clone()).collect()
    };
    assert_eq!(titles("q=kiem+ton").await, ["Kiếm Tôn", "Kiếm Tông"]);
    for sort in ["updated", "new", "reads", "rating"] {
        // All values of the lists are equal here: the newest id first.
        let order = titles(&format!("q=kiem+ton&sort={sort}")).await;
        assert_eq!(order, ["Kiếm Tông", "Kiếm Tôn"], "{sort}");
    }
}
