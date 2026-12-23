//! `AppError::source` (M0-06a): the cause chain is there for code that asks for it.

use std::error::Error as _;

use kernel::AppError;

#[test]
fn source_gives_the_whole_chain() {
    let err = AppError::internal(anyhow::anyhow!("disk full").context("cannot save"));
    let source = err.source().expect("an internal error has a source");
    assert_eq!(source.to_string(), "cannot save");
    assert_eq!(source.source().expect("nested").to_string(), "disk full");
    assert_eq!(err.to_string(), "internal.error (500)");
    assert_eq!(
        format!("{:#}", anyhow::Error::from(err)),
        "internal.error (500): cannot save: disk full"
    );
    assert!(AppError::not_found("story.not_found").source().is_none());
}
