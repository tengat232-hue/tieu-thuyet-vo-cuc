//! Acceptance tests for CN-03 (the day of Vietnam, one function for everybody).
//!
//! Written by claude-test-author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/CN-03/` and checks
//! that every test below runs and passes.
#![allow(clippy::pedantic)]

use kernel::{Timestamp, vietnam_day};
use proptest::prelude::*;
use time::macros::{date, datetime};
use time::{Date, OffsetDateTime};

/// 1970-01-01 is day 2,440,588 of the Julian calendar; Vietnam is 7 hours ahead.
fn reference(unix: i64) -> Date {
    let day = (unix + 7 * 3_600).div_euclid(86_400);
    Date::from_julian_day(i32::try_from(day + 2_440_588).unwrap()).unwrap()
}

mod day {
    use super::*;

    #[test]
    fn changes_at_17_utc() {
        for (at, day) in [
            (
                datetime!(2027-01-15 16:59:59.999_999_999 UTC),
                date!(2027 - 01 - 15),
            ),
            (datetime!(2027-01-15 17:00 UTC), date!(2027 - 01 - 16)),
            (datetime!(2027-01-15 00:00 UTC), date!(2027 - 01 - 15)),
            (datetime!(2026-12-31 16:59:59 UTC), date!(2026 - 12 - 31)),
            (datetime!(2026-12-31 17:00 UTC), date!(2027 - 01 - 01)),
            (datetime!(2028-02-28 17:00 UTC), date!(2028 - 02 - 29)),
            // The same moment, written in another zone; in July as in January.
            (datetime!(2027-07-15 23:59:59 +7), date!(2027 - 07 - 15)),
            (datetime!(2027-07-15 10:00 -7), date!(2027 - 07 - 16)),
        ] {
            assert_eq!(vietnam_day(Timestamp::from_offset(at)), day, "{at}");
        }
    }

    proptest! {
        #[test]
        fn prop_matches_reference(unix in 0_i64..4_102_444_800, nano in 0_i64..1_000_000_000) {
            let at = OffsetDateTime::from_unix_timestamp(unix).unwrap();
            let at = Timestamp::from_offset(at + time::Duration::nanoseconds(nano));
            prop_assert_eq!(vietnam_day(at), reference(unix));
        }
    }
}
