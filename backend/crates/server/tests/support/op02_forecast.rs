//! Holt's forecast of ALGORITHMS-MATH §13.

use std::time::{SystemTime, UNIX_EPOCH};

use server::alerts::forecast::Holt;

/// xorshift: numbers from 0 to 1.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn dice() -> Dice {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let seed = u64::try_from(now.as_nanos() % u128::from(u32::MAX)).unwrap() + 1;
    println!("seed {seed}");
    Dice(seed)
}

fn near(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-9 * right.abs().max(1.0)
}

fn fed(values: &[f64]) -> Holt {
    let mut state = Holt::new(values[0], values[1]);
    for value in &values[2..] {
        state = state.next(*value);
    }
    state
}

#[test]
fn linear_growth_exact() {
    let mut dice = dice();
    for _ in 0..200 {
        let (start, slope) = (dice.roll() * 1e12, dice.roll() * 1e9 + 1.0);
        let days: Vec<f64> = (0..30).map(|day| start + slope * f64::from(day)).collect();
        let state = fed(&days);
        let error = (state.trend - slope).abs() / slope;
        assert!(error < 0.01, "slope {slope}, found {}", state.trend);
        let level = days[29];
        let capacity = (level + slope * 45.0) / 0.9;
        let left = state.days_left(capacity).expect("it grows");
        assert!((left - 45.0).abs() < 0.5, "{left}");
    }
}

#[test]
fn same_as_the_formula() {
    let mut dice = dice();
    for _ in 0..200 {
        let values: Vec<f64> = (0..20).map(|_| dice.roll() * 1_000.0).collect();
        // The formula of the document, written again.
        let (mut level, mut trend) = (values[1], values[1] - values[0]);
        for value in &values[2..] {
            let before = level;
            level = 0.3 * value + (1.0 - 0.3) * (level + trend);
            trend = 0.1 * (level - before) + (1.0 - 0.1) * trend;
        }
        let state = fed(&values);
        assert!(near(state.level, level), "{} {level}", state.level);
        assert!(near(state.trend, trend), "{} {trend}", state.trend);
        let left = state.days_left(1_000.0);
        if trend > 0.0 {
            let want = ((900.0 - level) / trend).max(0.0);
            assert!(near(left.expect("it grows"), want), "{left:?} {want}");
        } else {
            assert_eq!(left, None);
        }
    }
}

#[test]
fn no_growth_is_no_forecast() {
    assert_eq!(fed(&[500.0, 500.0]).days_left(1_000.0), None);
    assert_eq!(fed(&[500.0, 400.0]).days_left(1_000.0), None);
    assert_eq!(fed(&[500.0, 510.0]).days_left(1_000.0), Some(39.0));
    assert_eq!(fed(&[890.0, 950.0]).days_left(1_000.0), Some(0.0));
    // Days without growth are values like others: one jump is no trend yet.
    let state = fed(&[500.0, 500.0, 600.0]);
    assert!(
        near(state.level, 530.0) && near(state.trend, 3.0),
        "{state:?}"
    );
}
