//! Coder's own test (M0-34): the usage text names every command, and the commands that
//! came from different modules are all reached.

use std::process::{Command, Output};

fn vocuc(args: &[&str]) -> (Option<i32>, String) {
    // Port 1 on the loopback address: nothing listens there.
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_vocuc"))
        .args(args)
        .env("VOCUC_BIND", "127.0.0.1:1")
        .output()
        .expect("run vocuc");
    assert!(stdout.is_empty(), "{args:?}: nothing on stdout");
    (
        status.code(),
        String::from_utf8(stderr).expect("UTF-8 on stderr"),
    )
}

#[test]
fn usage_names_every_command() {
    for args in [&[][..], &["no-such-command"]] {
        let (code, message) = vocuc(args);
        assert_eq!(code, Some(2), "{args:?}");
        for command in [
            "serve",
            "worker",
            "migrate",
            "openapi",
            "cache-tags --json",
            "error-codes --json",
            "check",
            "healthcheck",
            "seed --test-data",
            "publish --story",
            "add-story --title",
        ] {
            assert!(
                message.contains(&format!("<{command}"))
                    || message.contains(&format!("|{command}")),
                "{command} is missing in {message:?}"
            );
        }
    }
}

#[test]
fn every_command_answers_for_itself() {
    for (args, reason) in [
        (&["healthcheck"][..], "healthcheck: connect 127.0.0.1:1"),
        (&["publish"], "--story is required"),
        (&["add-story"], "--title is required"),
    ] {
        let (code, message) = vocuc(args);
        assert_eq!(code, Some(1), "{args:?}: {message}");
        assert!(message.starts_with(reason), "{args:?}: {message}");
    }
}
