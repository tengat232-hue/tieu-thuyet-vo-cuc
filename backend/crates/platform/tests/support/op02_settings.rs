//! The two settings of OP-02.

use platform::Config;

use crate::common::settings;

#[test]
fn heartbeat_address_is_checked_and_never_shown() {
    for good in [
        "https://signals.example/ping/bi-mat",
        "http://127.0.0.1:8099/ping/bi-mat",
        "http://[::1]:8099/ping/bi-mat",
        "http://localhost:8099/ping/bi-mat",
    ] {
        let config = settings(&[("VOCUC_HEARTBEAT_URL", good)]).expect(good);
        let url = config.heartbeat_url.as_ref().expect("the address is kept");
        assert_eq!(url.expose().as_str(), good);
        assert!(!format!("{config:?}").contains("bi-mat"), "Debug shows it");
    }
    for bad in [
        "http://signals.example/ping/bi-mat",
        "http://127.0.0.1.example.org/ping/bi-mat",
        "http://10.0.0.1/ping/bi-mat",
        "ftp://signals.example/ping/bi-mat",
        "signals.example/ping/bi-mat",
        "bi-mat",
    ] {
        let error = settings(&[("VOCUC_HEARTBEAT_URL", bad)]).expect_err(bad);
        assert_eq!(error.problems.len(), 1, "{bad}: {:?}", error.problems);
        let text = format!("{error} {error:?}");
        assert!(text.contains("VOCUC_HEARTBEAT_URL"), "{bad}: {text}");
        assert!(!text.contains("bi-mat"), "the error shows the address");
    }
}

#[test]
fn state_folder_is_an_absolute_path() {
    let config = settings(&[("VOCUC_STATE_DIR", "/var/lib/vocuc/state")]).unwrap();
    let folder = config.state_dir.expect("the folder is kept");
    assert_eq!(folder.to_str(), Some("/var/lib/vocuc/state"));
    let error = settings(&[("VOCUC_STATE_DIR", "state/here")]).unwrap_err();
    assert_eq!(error.problems.len(), 1, "{:?}", error.problems);
    assert!(error.problems[0].contains("VOCUC_STATE_DIR"));
}

#[test]
fn both_are_optional() {
    for config in [
        settings(&[]).unwrap(),
        settings(&[("VOCUC_HEARTBEAT_URL", ""), ("VOCUC_STATE_DIR", "")]).unwrap(),
    ] {
        assert!(config.heartbeat_url.is_none());
        assert!(config.state_dir.is_none());
    }
    // The program reads only the names of this list from its environment.
    for name in ["VOCUC_HEARTBEAT_URL", "VOCUC_STATE_DIR"] {
        assert!(Config::VARIABLES.contains(&name), "{name}");
    }
}
