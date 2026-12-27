//! Holt's linear smoothing (ALGORITHMS-MATH section 13).

const ALPHA: f64 = 0.3;
const BETA: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Holt {
    pub level: f64,
    pub trend: f64,
}

impl Holt {
    /// From the first two values.
    pub fn new(first: f64, second: f64) -> Self {
        Self {
            level: second,
            trend: second - first,
        }
    }

    pub fn next(self, value: f64) -> Self {
        let level = ALPHA * value + (1.0 - ALPHA) * (self.level + self.trend);
        let trend = BETA * (level - self.level) + (1.0 - BETA) * self.trend;
        Self { level, trend }
    }

    /// Days until 90% of the capacity.
    pub fn days_left(&self, capacity: f64) -> Option<f64> {
        (self.trend > 0.0).then(|| ((0.9 * capacity - self.level) / self.trend).max(0.0))
    }
}
