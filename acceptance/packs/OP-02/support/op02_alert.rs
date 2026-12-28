//! Alerts: each limit on both sides, no false alarm, no message twice.

use std::sync::Arc;
use std::time::{Duration, Instant};

use server::alerts::EVERY;
use tokio_util::sync::CancellationToken;

use crate::common::{Gate, Proxy, listen, password, until};
use crate::site::{Answer, DAY, HOUR, Site, answers, ask};

fn begins(kind: &str) -> Vec<String> {
    vec![format!("BÁO ĐỘNG [{kind}]")]
}

fn goes_on(kind: &str, suppressed: u32) -> Vec<String> {
    vec![format!("VẪN CÒN [{kind}] +{suppressed}")]
}

fn is_over(kind: &str) -> Vec<String> {
    vec![format!("ĐÃ HẾT [{kind}]")]
}

/// `None`: nobody is woken.
fn first(kind: Option<&str>) -> Vec<String> {
    kind.map(begins).unwrap_or_default()
}

const QUIET: [&str; 0] = [];

#[tokio::test]
async fn one_error_at_night_is_quiet() {
    // (errors, requests, alarm)
    for (errors, total, alarm) in [
        (0, 0, false),
        (1, 50, false),
        (9, 100, false),
        (10, 100, true),
        (10, 500, false),
        (10, 499, true),
        (11, 500, true),
    ] {
        let site = Site::new().await;
        site.traffic(errors, total).await;
        let want = first(alarm.then_some("errors"));
        assert_eq!(site.round().await, want, "{errors} of {total}");
    }
}

#[tokio::test]
async fn errors_are_answers_of_the_last_five_minutes() {
    let site = Site::new().await;
    let counts = site.counts();
    let app = counts.count(answers());
    // Neither a probe nor a wrong address of a visitor is an error of the site,
    // and healthy probes do not hide one.
    ask(&app, "/ready", 40).await;
    ask(&app, "/missing", 40).await;
    counts.flush(&site.test.db).await.unwrap();
    assert_eq!(site.round().await, QUIET);
    ask(&app, "/health", 2_000).await;
    ask(&app, "/busy", 5).await;
    ask(&app, "/broken", 5).await;
    counts.flush(&site.test.db).await.unwrap();
    site.wait(60);
    assert_eq!(site.round().await, begins("errors"), "10 of 50");

    // The minute of the errors and the four after it.
    site.wait(180);
    assert_eq!(site.round().await, QUIET, "still, but no second message");
    site.wait(60);
    assert_eq!(site.round().await, is_over("errors"));
}

#[tokio::test]
async fn counts_survive_an_outage_and_are_added_once() {
    let site = Site::new().await;
    let proxy = Proxy::start().await;
    let db = proxy.db(site.test.name(), 1).await;
    let counts = site.counts();
    let app = counts.count(answers());
    ask(&app, "/broken", 9).await;
    ask(&app, "/good", 91).await;
    proxy.set(Gate::Shut);
    counts.flush(&db).await.expect_err("the database is gone");
    proxy.set(Gate::Open);
    counts.flush(&db).await.unwrap();
    counts.flush(&db).await.unwrap();
    assert_eq!(site.round().await, QUIET, "9 of 100, not 18 of 200");
    // A second program counts in the same minute: both together are ten.
    site.traffic(1, 1).await;
    site.wait(60);
    assert_eq!(site.round().await, begins("errors"));
}

#[tokio::test]
async fn waiting_and_dead_jobs() {
    #[rustfmt::skip]
    let table = [
        // Values for: lane, run_at, locked_by, locked_until, finished_at, dead_at
        ("0, $1 - interval '120 s', null, null, null, null", None),
        ("0, $1 - interval '121 s', null, null, null, null", Some("jobs_urgent")),
        ("1, $1 - interval '1800 s', null, null, null, null", None),
        ("1, $1 - interval '1801 s', null, null, null, null", Some("jobs_normal")),
        ("2, $1 - interval '1800 s', null, null, null, null", None),
        ("2, $1 - interval '1801 s', null, null, null, null", Some("jobs_normal")),
        // Planned for later, running, done.
        ("0, $1 + interval '1 h', null, null, null, null", None),
        ("0, $1 - interval '1 h', 'w', $1 + interval '1 s', null, null", None),
        ("0, $1 - interval '1 h', null, null, $1, null", None),
        // Its worker disappeared: it waits since the end of the lease.
        ("0, $1 - interval '1 h', 'w', $1 - interval '120 s', null, null", None),
        ("0, $1 - interval '1 h', 'w', $1 - interval '121 s', null, null", Some("jobs_urgent")),
        ("0, $1 - interval '1 h', null, null, $1, $1", Some("jobs_dead")),
    ];
    for (values, want) in table {
        let site = Site::new().await;
        let values = values.replace("$1", "$1::timestamptz");
        site.sql(&format!(
            "insert into platform.jobs
                    (kind, lane, run_at, locked_by, locked_until, finished_at, dead_at)
             values ('op02.probe', {values})"
        ))
        .await;
        assert_eq!(site.round().await, first(want), "{values}");
    }
}

async fn job_dies(site: &Site, minutes_ago: u32) {
    site.sql(&format!(
        "insert into platform.jobs (kind, finished_at, dead_at)
         select 'op02.dead', at, at
         from (select $1::timestamptz - interval '{minutes_ago} minutes' as at) as death"
    ))
    .await;
}

#[tokio::test]
async fn a_dead_job_is_an_alarm_for_one_hour() {
    let site = Site::new().await;
    // Older ones are only counted.
    job_dies(&site, 60).await;
    job_dies(&site, 3 * 24 * 60).await;
    assert_eq!(site.round().await, QUIET);
    // (seconds since the last step, one more dies, what the owner gets, last hour, all)
    for (seconds, dies, want, recent, all) in [
        (60, true, begins("jobs_dead"), 1, 3),
        (30 * 60, true, goes_on("jobs_dead", 0), 2, 4),
        // The first one died exactly 60 minutes ago; the second prolongs the alarm.
        (30 * 60, false, goes_on("jobs_dead", 0), 1, 4),
        // 59:59 after the second one, and 60:00.
        (30 * 60 - 1, false, vec![], 1, 4),
        (1, false, is_over("jobs_dead"), 0, 4),
        (60 * 60, false, vec![], 0, 4),
    ] {
        site.wait(seconds);
        site.reports();
        if dies {
            job_dies(&site, 0).await;
        }
        assert_eq!(site.round().await, want, "{recent} of {all}");
        if !want.is_empty() {
            let detail = format!("Hỏng trong 60 phút qua: {recent}. Tất cả: {all}.");
            assert_eq!(site.phone.detail(), detail);
        }
    }
}

#[tokio::test]
async fn reports_of_the_host() {
    const GIB: u64 = 1 << 30;
    let site = Site::new().await;
    let table = [
        (site.backup(26 * HOUR, Some(60), 0), None),
        (site.backup(26 * HOUR + 1, Some(60), 0), Some("backup")),
        (site.backup(HOUR, Some(1_800), 0), None),
        (site.backup(HOUR, Some(1_801), 0), Some("collection")),
        // Without a second machine nothing is collected.
        (site.backup(HOUR, None, 0), None),
        (site.backup(HOUR, None, GIB - 1), None),
        (site.backup(HOUR, None, GIB), Some("wal")),
    ];
    for (report, want) in table {
        let site = Site::new().await;
        site.write("backup.json", &report);
        assert_eq!(site.round().await, first(want), "{report}");
    }
    for (left, want) in [
        (14 * DAY, None),
        (14 * DAY - 1, Some("certificate")),
        (13 * DAY, Some("certificate")),
        (-1, Some("certificate")),
    ] {
        let site = Site::new().await;
        site.write("certificate.json", &site.certificate(left));
        assert_eq!(site.round().await, first(want), "{left} s left");
    }
}

#[tokio::test]
async fn a_missing_or_damaged_report_is_a_problem() {
    let (lines, _guard) = listen();
    let site = Site::new().await;
    let good = site.backup(HOUR, Some(60), 0);
    let tomorrow = site.backup(-DAY, Some(60), 0);
    let damaged = [
        "",
        "{",
        "null",
        "bi-mat",
        &good[..good.len() - 1],
        r#"{"backup_at":"bi-mat","collected_at":null,"waiting_bytes":0}"#,
        // A field that is not there is not the same as `null`.
        r#"{"backup_at":"2027-01-15T09:00:00Z","waiting_bytes":0}"#,
        r#"{"backup_at":"2027-01-15T09:00:00Z","collected_at":null}"#,
        r#"{"collected_at":null,"waiting_bytes":0}"#,
        // A moment that has not come yet would keep the alarm silent for ever.
        &tomorrow,
    ];
    for content in damaged {
        let site = Site::new().await;
        site.write("backup.json", content);
        assert_eq!(site.round().await, begins("backup"), "{content}");
        site.reports();
        site.wait(60);
        assert_eq!(site.round().await, is_over("backup"), "{content}");
        assert!(!site.phone.asked().concat().contains("bi-mat"));
    }
    for (file, kind) in [
        ("backup.json", "backup"),
        ("certificate.json", "certificate"),
    ] {
        let site = Site::new().await;
        std::fs::remove_file(site.dir.join(file)).unwrap();
        assert_eq!(site.round().await, begins(kind), "{file} is missing");
        let site = Site::new().await;
        site.write(file, "{}");
        assert_eq!(site.round().await, begins(kind), "{file} is empty");
    }
    assert!(!lines.text().contains("bi-mat"), "{}", lines.text());
}

#[tokio::test]
async fn throttled_with_count() {
    let site = Site::new().await;
    site.stuck_job().await;
    let mut process = site.alerts();
    for minute in 0..95 {
        if minute == 45 || minute == 60 {
            process = site.alerts(); // a restart in the middle
        }
        process.round().await.unwrap();
        let want = match minute {
            0 => begins("jobs_urgent"),
            30 | 60 | 90 => goes_on("jobs_urgent", 29),
            _ => vec![],
        };
        assert_eq!(site.phone.take(), want, "minute {minute}");
        site.wait(60);
        site.reports();
    }
    site.job_done().await;
    process.round().await.unwrap();
    assert_eq!(site.phone.take(), is_over("jobs_urgent"));
    assert_eq!(site.phone.detail(), "", "the end is one line");
    for _ in 0..40 {
        site.wait(60);
        site.reports();
        process.round().await.unwrap();
    }
    assert_eq!(site.phone.take(), QUIET, "one message when it is over");
}

#[tokio::test]
async fn an_alarm_that_comes_and_goes() {
    let site = Site::new().await;
    let mut now = 0;
    // (minute, wrong, what the owner gets)
    for (minute, wrong, want) in [
        (0, true, begins("jobs_urgent")),
        (5, false, is_over("jobs_urgent")),
        // Within 30 minutes of the last alarm: no word about its return, and none
        // about an end of which nobody heard the beginning.
        (8, true, vec![]),
        (9, true, vec![]),
        (12, false, vec![]),
        (29, true, vec![]),
        (30, true, vec!["BÁO ĐỘNG [jobs_urgent] +3".to_owned()]),
        (31, false, is_over("jobs_urgent")),
        (62, true, begins("jobs_urgent")),
    ] {
        site.wait((minute - now) * 60);
        now = minute;
        site.reports();
        site.job_done().await;
        if wrong {
            site.stuck_job().await;
        }
        assert_eq!(site.round().await, want, "minute {minute}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_programs_send_one_message() {
    let site = Site::new().await;
    site.stuck_job().await;
    let (one, two) = (Arc::new(site.alerts()), Arc::new(site.alerts()));
    for turn in 0..50 {
        // The second minute of each turn is suppressed: once, not twice.
        for alarm in [true, false] {
            let start = Arc::new(tokio::sync::Barrier::new(2));
            let both = [&one, &two].map(|alerts| {
                let (alerts, start) = (Arc::clone(alerts), Arc::clone(&start));
                tokio::spawn(async move {
                    start.wait().await;
                    alerts.round().await
                })
            });
            for program in both {
                program.await.unwrap().expect("the round works");
            }
            let want = match (alarm, turn) {
                (true, 0) => begins("jobs_urgent"),
                (true, _) => goes_on("jobs_urgent", 1),
                (false, _) => vec![],
            };
            assert_eq!(site.phone.take(), want, "turn {turn}");
            site.wait(if alarm { 60 } else { 30 * 60 });
            site.reports();
        }
    }
}

#[tokio::test]
async fn telegram_refuses() {
    let (lines, _guard) = listen();
    let site = Site::new().await;
    site.stuck_job().await;
    site.set_disk(None);
    site.phone.rule(&[("[jobs_urgent]", Answer::No)]);
    assert_eq!(site.round().await, begins("disk"), "the others arrive");
    let failed = lines.with("alert could not be sent");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["alert"], "jobs_urgent");
    assert!(failed[0]["error"].as_str().unwrap().contains("503"));
    assert!(!lines.text().contains("BÁO ĐỘNG"), "the text is in the log");
    assert!(!lines.text().contains("bi-mat"));

    // Nobody has heard of it: it comes with the next round, not after 30 minutes.
    site.phone.rule(&[]);
    site.wait(60);
    assert_eq!(site.round().await, ["BÁO ĐỘNG [jobs_urgent] +1"]);
    site.job_done().await;
    site.phone.rule(&[("[jobs_urgent]", Answer::No)]);
    site.wait(60);
    assert_eq!(site.round().await, QUIET);
    site.phone.rule(&[]);
    site.wait(60);
    assert_eq!(site.round().await, is_over("jobs_urgent"));
    site.wait(60);
    assert_eq!(site.round().await, QUIET);
}

#[tokio::test]
async fn telegram_does_not_answer() {
    let site = Site::new().await;
    site.stuck_job().await;
    site.set_disk(None);
    site.phone.rule(&[("[", Answer::Never)]);

    // The program is killed while it waits for the answer.
    let alerts = site.alerts();
    let killed = tokio::spawn(async move { alerts.round().await });
    until("both messages are on their way", async || {
        site.phone.asked().len() == 2
    })
    .await;
    killed.abort();
    killed.await.expect_err("killed");
    assert_eq!(site.phone.take(), QUIET);

    // It waits 10 s for all of them together, and the site answers meanwhile.
    site.wait(60);
    let alerts = site.alerts();
    let round = Instant::now();
    let slow = tokio::spawn(async move { alerts.round().await });
    until("both are tried again", async || {
        site.phone.asked().len() == 4
    })
    .await;
    let started = Instant::now();
    site.traffic(0, 50).await;
    assert!(started.elapsed() < Duration::from_secs(5), "requests wait");
    assert!(!slow.is_finished(), "Telegram gets more than a moment");
    slow.await.unwrap().expect("a silent Telegram is no error");
    let took = round.elapsed();
    assert!(
        took < Duration::from_secs(15),
        "one after the other: {took:?}"
    );

    site.phone.rule(&[]);
    site.wait(60);
    let heads = site.round().await;
    assert_eq!(heads, ["BÁO ĐỘNG [disk] +2", "BÁO ĐỘNG [jobs_urgent] +2"]);
}

#[tokio::test]
async fn disk_above_eighty_percent() {
    for (disk, want) in [
        (Some((0, 1_000)), None),
        (Some((800, 1_000)), None),
        (Some((801, 1_000)), Some("disk")),
        (Some((0, 0)), Some("disk")),
        (None, Some("disk")),
    ] {
        let site = Site::new().await;
        site.set_disk(disk);
        assert_eq!(site.round().await, first(want), "{disk:?}");
    }
    // The owner reads this number: rounded down.
    for (used, capacity, percent) in [(876, 1_000, 87), (2_399, 2_400, 99)] {
        let site = Site::new().await;
        site.set_disk(Some((used, capacity)));
        assert_eq!(site.round().await, begins("disk"));
        let detail = format!("Đĩa đã đầy {percent}% (giới hạn 80%).");
        assert_eq!(site.phone.detail(), detail);
    }
}

#[tokio::test]
async fn checks_that_fail_are_one_line_for_an_outage() {
    assert_eq!(EVERY, Duration::from_secs(60));
    let (lines, _guard) = listen();
    let site = Site::new().await;
    let proxy = Proxy::start().await;
    let db = proxy.db(site.test.name(), 1).await;
    let stop = CancellationToken::new();
    let every = Duration::from_millis(20);
    let running = tokio::spawn(site.alerts_with(db).run(every, stop.clone()));
    for outage in 1..=2 {
        proxy.set(Gate::Shut);
        proxy.tried(6).await;
        let failed = lines.with("alert checks failed");
        assert_eq!(failed.len(), outage, "one line, not one for each round");
        let line = failed.last().unwrap();
        assert_eq!(line["level"], "WARN");
        assert!(!line["error"].as_str().unwrap().is_empty(), "the reason");
        proxy.set(Gate::Open);
        until("the checks work again", async || {
            lines.with("alert checks work again").len() == outage
        })
        .await;
    }
    stop.cancel();
    running.await.unwrap();
    assert!(!lines.text().contains(&password()));
}

#[tokio::test]
async fn disk_that_fills_in_thirty_days() {
    // Ten a day. Full means 900 of 1,000: at 595 that is 30.5 days away, at 605
    // it is 29.5. The first 13 days are too few for a forecast.
    for (start, alarm_on) in [(455, 15), (605, 13)] {
        let site = Site::new().await;
        for day in 0..=alarm_on {
            site.set_disk(Some((start + day * 10, 1_000)));
            for round in 0..3 {
                site.reports();
                let alarm = day == alarm_on && round == 0;
                let want = first(alarm.then_some("disk"));
                assert_eq!(site.round().await, want, "from {start}: day {day}");
                site.wait(60);
            }
            site.wait(24 * 3_600 - 180);
        }
    }
}
