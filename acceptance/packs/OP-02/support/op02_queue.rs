//! The log has a thread and a queue of its own: a slow disk never holds up a request.

use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use platform::telemetry::{LOG_DROP_REPORT, LOG_QUEUE_LINES, LogQueue, queued, queued_with};
use serde_json::Value;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Default)]
struct State {
    open: bool,
    stuck: bool,
    broken: bool,
    /// Gets stuck only at the count of lost lines.
    stuck_at_count: bool,
    out: Vec<u8>,
}

/// A disk that writes nothing while it is shut.
#[derive(Clone, Default)]
struct Disk(Arc<(Mutex<State>, Condvar)>);

impl Write for Disk {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (state, changed) = &*self.0;
        let mut state = state.lock().unwrap();
        let count = String::from_utf8_lossy(buf).contains("log lines dropped");
        while !state.open || (state.stuck_at_count && count) {
            state.stuck = true;
            changed.notify_all();
            state = changed.wait(state).unwrap();
        }
        state.stuck = false;
        if state.broken {
            return Err(io::Error::other("no space left"));
        }
        state.out.extend_from_slice(buf);
        changed.notify_all();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Disk {
    fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }

    fn wait(&self, what: &str, done: impl Fn(&State) -> bool) {
        let guard = self.0.0.lock().unwrap();
        let (_guard, late) = self
            .0
            .1
            .wait_timeout_while(guard, Duration::from_secs(20), |state| !done(state))
            .unwrap();
        assert!(!late.timed_out(), "did not happen within 20 s: {what}");
    }

    fn text(&self) -> String {
        String::from_utf8(self.0.0.lock().unwrap().out.clone()).unwrap()
    }

    /// The lines that were written, and apart from them the counts of lost lines.
    fn read(&self) -> (Vec<String>, Vec<u64>) {
        let mut lines = Vec::new();
        let mut lost = Vec::new();
        for line in self.text().lines() {
            match serde_json::from_str::<Value>(line) {
                Ok(json) if json["message"] == "log lines dropped" => {
                    assert_eq!(json["level"], "WARN");
                    assert!(json["timestamp"].is_string(), "{line}");
                    lost.push(json["dropped"].as_u64().expect("a number"));
                }
                _ => lines.push(line.to_owned()),
            }
        }
        (lines, lost)
    }
}

fn say(queue: &LogQueue, line: &str) {
    let mut writer = queue.make_writer();
    writer.write_all(format!("{line}\n").as_bytes()).unwrap();
}

#[test]
fn a_stuck_disk_delays_nobody_and_lost_lines_are_counted() {
    assert_eq!(LOG_QUEUE_LINES, 10_000);
    assert_eq!(LOG_DROP_REPORT, Duration::from_secs(60));
    let disk = Disk::default();
    let queue = queued(disk.clone());
    say(&queue, "0");
    disk.wait("the thread writes the first line", |state| state.stuck);

    let started = Instant::now();
    for number in 1..=10_000 {
        say(&queue, &number.to_string());
    }
    assert_eq!(queue.dropped(), 0, "10,000 lines have room");
    for number in 10_001..=10_007 {
        say(&queue, &number.to_string());
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a caller waited"
    );
    assert_eq!(
        queue.dropped(),
        7,
        "the line after 10,000 is the first lost one"
    );

    disk.set(|state| state.open = true);
    assert!(queue.flush(Duration::from_secs(20)));
    let (lines, lost) = disk.read();
    let want: Vec<String> = (0..=10_000).map(|number: u32| number.to_string()).collect();
    assert!(
        lines == want,
        "whole lines, in their order; got {}",
        lines.len()
    );
    assert_eq!(lost, [7], "flush also writes the count, once");
    assert!(queue.flush(Duration::from_secs(20)));
    assert_eq!(disk.read().1, [7]);
}

#[test]
fn the_count_is_written_once_for_each_period() {
    let disk = Disk::default();
    let queue = queued_with(disk.clone(), 1, Duration::from_millis(200));
    // (lines that are lost, the counts in the log afterwards)
    for (lost, counts) in [(3, vec![3]), (1, vec![3, 1])] {
        disk.set(|state| state.open = false);
        say(&queue, "in the hand of the thread");
        disk.wait("the thread is stuck", |state| state.stuck);
        say(&queue, "in the queue");
        for _ in 0..lost {
            say(&queue, "lost");
        }
        disk.set(|state| state.open = true);
        // Nobody writes a further line: the thread reports by itself.
        let reports = counts.len();
        disk.wait("the count", |state| {
            let text = String::from_utf8_lossy(&state.out);
            text.matches("log lines dropped").count() >= reports
        });
        assert_eq!(disk.read().1, counts);
    }
    assert_eq!(queue.dropped(), 4, "all since the start");
    assert!(!disk.text().contains("lost\n"));

    let quiet = Disk::default();
    quiet.set(|state| state.open = true);
    let queue = queued_with(quiet.clone(), 8, Duration::from_millis(1));
    say(&queue, "one");
    assert!(queue.flush(Duration::from_secs(20)));
    assert_eq!(
        quiet.read(),
        (vec!["one".to_owned()], vec![]),
        "no count of 0"
    );
}

#[test]
fn the_count_waits_for_its_period_and_flush_waits_for_the_count() {
    let disk = Disk::default();
    let queue = queued_with(disk.clone(), 1, Duration::from_secs(60));
    say(&queue, "first");
    disk.wait("the thread is stuck", |state| state.stuck);
    say(&queue, "second");
    say(&queue, "lost");
    disk.set(|state| (state.open, state.stuck_at_count) = (true, true));
    // The thread has nothing to do again and again; the minute is not over.
    let mut line = "second".to_owned();
    for number in 0..100 {
        let end = format!("{line}\n");
        disk.wait("the line is written, and no count", |state| {
            state.out.ends_with(end.as_bytes())
        });
        line = format!("line {number}");
        say(&queue, &line);
    }

    // All lines are out, but the count is not.
    assert!(!queue.flush(Duration::from_millis(200)), "no count yet");
    disk.set(|state| state.stuck_at_count = false);
    assert!(queue.flush(Duration::from_secs(20)));
    let (lines, lost) = disk.read();
    assert_eq!((lines.len(), lost), (102, vec![1]));
}

#[test]
fn flush_does_not_wait_for_ever() {
    let disk = Disk::default();
    let queue = queued_with(disk.clone(), 8, Duration::from_secs(60));
    say(&queue, "one");
    let started = Instant::now();
    assert!(
        !queue.flush(Duration::from_millis(100)),
        "nothing is written"
    );
    assert!(started.elapsed() >= Duration::from_millis(100));
    assert!(started.elapsed() < Duration::from_secs(5));
    disk.set(|state| state.open = true);
    assert!(queue.flush(Duration::from_secs(20)));
    assert_eq!(disk.read().0, ["one"]);
}

#[test]
fn a_disk_that_fails_does_not_end_the_log() {
    let disk = Disk::default();
    disk.set(|state| (state.open, state.broken) = (true, true));
    let queue = queued_with(disk.clone(), 8, Duration::from_secs(60));
    say(&queue, "this one fails");
    assert!(
        queue.flush(Duration::from_secs(20)),
        "a failed line is done"
    );
    disk.set(|state| state.broken = false);
    say(&queue, "this one works");
    assert!(queue.flush(Duration::from_secs(20)));
    assert_eq!(disk.read().0, ["this one works"]);
}
