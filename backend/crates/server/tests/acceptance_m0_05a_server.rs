//! Acceptance test for M0-05a: the binary knows every migration it ships.
//!
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/M0-05a/`.
#![allow(clippy::pedantic)]

mod server_crate {
    #[test]
    fn known_migrations_match_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        let mut files: Vec<i64> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".sql"))
            .map(|name| name.split('_').next().unwrap().parse().unwrap())
            .collect();
        files.sort_unstable();
        assert!(files.contains(&5), "0005_platform_job_safety.sql exists");
        assert_eq!(server::KNOWN_MIGRATIONS, files.as_slice());
    }
}
