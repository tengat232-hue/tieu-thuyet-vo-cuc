//! Clock port: production uses `SystemClock`, tests use `FixedClock`.

use crate::Timestamp;
use std::sync::Mutex;
use std::time::Duration;

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

pub struct FixedClock(Mutex<Timestamp>);

impl FixedClock {
    #[must_use]
    pub const fn new(at: Timestamp) -> Self {
        Self(Mutex::new(at))
    }

    pub fn advance(&self, d: Duration) {
        let mut guard = self.0.lock().expect("fixed clock poisoned");
        *guard = guard.add(d);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        *self.0.lock().expect("fixed clock poisoned")
    }
}

/// Verify run only.
#[must_use]
pub const fn verify_big(n: u32) -> bool {
    n > 10
}

#[cfg(test)]
mod verify_tests {
    #[test]
    fn verify_big_works() {
        assert!(super::verify_big(11));
        assert!(!super::verify_big(5));
        assert!(!super::verify_big(10));
    }
}
