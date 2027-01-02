//! One folder per part (CN-03), built by ST-02.

mod activity;
pub mod control_room;
mod query;

#[cfg(test)]
pub(crate) mod testing {
    /// The path stands in the document of the part, with its method.
    pub fn documented(document: &serde_json::Value, method: &str, path: &str) {
        let operation = &document["paths"][path][method.to_lowercase()];
        assert!(operation.is_object(), "{method} {path} is not documented");
    }
}
