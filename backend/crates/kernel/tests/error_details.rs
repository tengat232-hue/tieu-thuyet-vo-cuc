//! `AppError::with_details` (PL-02): data for the reader that no log may show.

use kernel::AppError;
use serde_json::json;

#[test]
fn details_are_kept_and_hidden_from_debug() {
    let plain = AppError::conflict("acc.plain");
    assert_eq!(plain.details, None);
    let error = plain.with_details(json!({ "note": "secret" }));
    assert_eq!((error.code, error.status), ("acc.plain", 409));
    assert_eq!(error.details, Some(json!({ "note": "secret" })));
    let debug = format!("{error:?} {error:#?} {error}");
    assert!(debug.contains("acc.plain") && debug.contains("details"));
    assert!(!debug.contains("secret"), "{debug}");
}
