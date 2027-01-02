//! The parameters of the lists and their cursors.

use std::collections::BTreeMap;

use kernel::{AppError, Cursor};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) type Params = [(String, String)];

const MOST: u32 = 50;

/// The parameters that were read, with every wrong field.
pub(crate) struct Reader<'a> {
    params: &'a Params,
    wrong: BTreeMap<String, &'static str>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(params: &'a Params) -> Self {
        Self {
            params,
            wrong: BTreeMap::new(),
        }
    }

    pub(crate) fn text(&self, name: &str) -> Option<&'a str> {
        let found = self.params.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    pub(crate) fn wrong(&mut self, name: &str, why: &'static str) {
        self.wrong.insert(name.to_owned(), why);
    }

    /// A value that `read` understands; anything else is `invalid`.
    pub(crate) fn value<T>(&mut self, name: &str, read: fn(&str) -> Option<T>) -> Option<T> {
        let text = self.text(name)?;
        let value = read(text);
        if value.is_none() {
            self.wrong(name, "invalid");
        }
        value
    }

    pub(crate) fn limit(&mut self) -> u32 {
        let Some(text) = self.text("limit") else {
            return 20;
        };
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            self.wrong("limit", "invalid");
            return 0;
        }
        // Only a number that does not fit cannot be read.
        let limit: u32 = text.parse().unwrap_or(u32::MAX);
        if limit == 0 {
            self.wrong("limit", "too_small");
        } else if limit > MOST {
            self.wrong("limit", "too_large");
        }
        limit
    }

    pub(crate) fn done(self) -> Result<(), AppError> {
        if self.wrong.is_empty() {
            return Ok(());
        }
        Err(AppError::invalid("comment.bad_filter", self.wrong))
    }
}

/// The last row of a page, and the list that it belongs to.
#[derive(Serialize, Deserialize)]
pub(crate) struct Mark {
    pub list: String,
    pub replies: i32,
    pub micros: i64,
    pub id: Uuid,
}

impl Mark {
    /// The mark in the address, if it was made for this list.
    pub(crate) fn from(text: Option<&str>, list: &str) -> Result<Option<Self>, AppError> {
        let Some(text) = text else { return Ok(None) };
        let mark: Self = Cursor::from_raw(text).decode()?;
        if mark.list.is_empty() && !list.is_empty() {
            return Err(AppError::invalid("pagination.bad_cursor", BTreeMap::new()));
        }
        Ok(Some(mark))
    }

    pub(crate) fn encode(&self) -> String {
        Cursor::encode(self).as_str().to_owned()
    }
}

/// Cut the one row too many, which only says that there is another page.
pub(crate) fn cut<T>(rows: &mut Vec<T>, limit: u32) -> bool {
    let limit = limit as usize;
    let more = rows.len() > limit;
    rows.truncate(limit);
    more
}
