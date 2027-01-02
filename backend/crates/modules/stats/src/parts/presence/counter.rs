//! Who gave a sign of life in the last minutes (ALGORITHMS-R1 section 18).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kernel::Timestamp;

use crate::api::ViewerKey;

/// More readers than this are not counted, so invented ids cannot fill the memory.
pub const MAX_READERS: usize = 100_000;
/// The running minute and the five before it.
const MINUTES: i64 = 6;

/// The readers of this process. A sign costs O(1), and nobody is kept longer than the window.
#[derive(Debug, Default)]
pub struct Presence(Mutex<Readers>);

#[derive(Debug)]
struct Readers {
    /// The newest minute that was seen.
    newest: i64,
    last: HashMap<ViewerKey, i64>,
    /// The readers by the minute of their last sign; a minute has the place `minute % 6`.
    buckets: [HashSet<ViewerKey>; 6],
}

impl Default for Readers {
    fn default() -> Self {
        Self {
            newest: i64::MIN,
            last: HashMap::new(),
            buckets: std::array::from_fn(|_| HashSet::new()),
        }
    }
}

fn minute(at: Timestamp) -> i64 {
    at.as_offset().unix_timestamp().div_euclid(60)
}

fn place(minute: i64) -> usize {
    usize::try_from(minute.rem_euclid(MINUTES)).unwrap_or(0)
}

impl Readers {
    /// Goes on to this minute and forgets who left the window.
    fn go_to(&mut self, minute: i64) {
        let steps = minute.saturating_sub(self.newest).clamp(0, MINUTES);
        for passed in 0..steps {
            for reader in self.buckets[place(minute - passed)].drain() {
                self.last.remove(&reader);
            }
        }
        self.newest = self.newest.max(minute);
    }

    fn sign(&mut self, reader: ViewerKey, minute: i64) {
        self.go_to(minute);
        if minute <= self.newest - MINUTES {
            return;
        }
        match self.last.get(&reader) {
            Some(before) if *before >= minute => return,
            Some(before) => {
                self.buckets[place(*before)].remove(&reader);
            }
            None if self.last.len() >= MAX_READERS => return,
            None => {}
        }
        self.last.insert(reader, minute);
        self.buckets[place(minute)].insert(reader);
    }
}

impl Presence {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn readers(&self) -> MutexGuard<'_, Readers> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The reader is here at this moment.
    pub fn sign(&self, viewer: ViewerKey, at: Timestamp) {
        self.readers().sign(viewer, minute(at));
    }

    /// How many readers are online.
    #[must_use]
    pub fn online(&self, now: Timestamp) -> u32 {
        let mut readers = self.readers();
        readers.go_to(minute(now));
        u32::try_from(readers.last.len()).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.readers().last.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
