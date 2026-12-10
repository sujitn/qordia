//! The `Clock` port and the timestamp it returns.

use core::time::Duration;

/// Wall-clock time in milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(u64);

impl Timestamp {
    /// The Unix epoch.
    pub const EPOCH: Self = Self(0);

    /// A timestamp `millis` milliseconds after the epoch.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// Milliseconds since the epoch.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// `self + duration`, or the last timestamp there is.
    #[must_use]
    pub fn saturating_add(self, duration: Duration) -> Self {
        let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        Self(self.0.saturating_add(millis))
    }

    /// Time elapsed since `earlier`, or zero if `earlier` is in the future.
    #[must_use]
    pub const fn saturating_since(self, earlier: Self) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }

    /// The time in UTC as ISO 8601 with milliseconds, as JavaScript's `toISOString` writes
    /// it for years up to 9999: `2026-12-02T11:30:45.123Z`. Later years get more digits.
    #[must_use]
    pub fn to_iso8601(self) -> String {
        let (days, millis_of_day) = (self.0 / DAY_MILLIS, self.0 % DAY_MILLIS);
        let (year, month, day) = civil_from_days(days);
        let seconds = millis_of_day / 1000;
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60,
            millis_of_day % 1000
        )
    }

    /// The time as [`Self::to_iso8601`] writes it, without its separators, for names that sort by
    /// it: `20261202T113045123Z`.
    #[must_use]
    pub fn to_compact(self) -> String {
        let iso = self.to_iso8601();
        iso.chars().filter(char::is_ascii_alphanumeric).collect()
    }

    /// The time `iso` names, written as [`Self::to_iso8601`] writes it, from 1970 to 9999.
    #[must_use]
    pub fn from_iso8601(iso: &str) -> Option<Self> {
        let number = |from: usize, to: usize| iso.get(from..to)?.parse::<u64>().ok();
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute) = (number(11, 13)?, number(14, 16)?);
        let (second, milli) = (number(17, 19)?, number(20, 23)?);
        if year < 1970 || !(1..=12).contains(&month) || day == 0 || day > 31 {
            return None;
        }
        let minutes = (days_from_civil(year, month, day) * 24 + hour) * 60 + minute;
        let time = Self((minutes * 60 + second) * 1000 + milli);
        // Only what it writes reads back: no other separators, and no 30 February.
        (time.to_iso8601() == iso).then_some(time)
    }
}

const DAY_MILLIS: u64 = 86_400_000;

/// Days from 1970-01-01 to a proleptic Gregorian date from then on, by Hinnant's
/// `days_from_civil`, the inverse of [`civil_from_days`].
const fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, year_of_era) = (year / 400, year % 400);
    let month_from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The proleptic Gregorian date `days` after 1970-01-01, by Howard Hinnant's
/// `civil_from_days`: shift to years starting in March (so the leap day comes last), split
/// into 400-year eras of 146,097 days, then find the year, day of year and month in the era.
const fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468; // days from 0000-03-01 to 1970-01-01
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = era * 400 + year_of_era + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// Where domain code gets the current time. Domain crates never read the system clock.
pub trait Clock: Send + Sync {
    /// The current time.
    fn now(&self) -> Timestamp;
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_compact_time_has_no_separators() {
        let time = Timestamp::from_iso8601("2026-12-02T11:30:45.123Z").unwrap();
        assert_eq!(time.to_compact(), "20261202T113045123Z");
    }

    #[test]
    fn adding_stops_at_the_last_timestamp() {
        let last = Timestamp::from_millis(u64::MAX);
        let late = Timestamp::from_millis(u64::MAX - 1);
        assert_eq!(late.saturating_add(Duration::from_millis(2)), last);
        assert_eq!(Timestamp::EPOCH.saturating_add(Duration::MAX), last);
    }

    #[test]
    fn saturating_since_never_goes_negative() {
        let early = Timestamp::from_millis(10);
        let late = Timestamp::from_millis(25);
        assert_eq!(late.saturating_since(early), Duration::from_millis(15));
        assert_eq!(early.saturating_since(late), Duration::ZERO);
    }

    #[test]
    fn iso8601_matches_javascript() {
        let cases = [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (1_796_211_045_123, "2026-12-02T11:30:45.123Z"),
            (253_402_300_799_999, "9999-12-31T23:59:59.999Z"),
        ];
        for (millis, iso) in cases {
            assert_eq!(Timestamp::from_millis(millis).to_iso8601(), iso);
        }
    }

    #[test]
    fn only_what_it_writes_reads_back() {
        let read = Timestamp::from_iso8601("2026-12-02T11:30:45.123Z");
        assert_eq!(read, Some(Timestamp::from_millis(1_796_211_045_123)));
        for iso in [
            "2026-02-30T00:00:00.000Z",
            "2026-12-02 11:30:45.123Z",
            "2026-12-02T11:30:45.123",
            "2026-12-02T11:30:45Z",
            "1969-12-31T23:59:59.999Z",
            "2026-13-01T00:00:00.000Z",
            "2026-00-01T00:00:00.000Z",
            "2026-01-00T00:00:00.000Z",
            "2026-12-02T24:00:00.000Z",
            "+026-12-02T11:30:45.123Z",
            "",
        ] {
            assert_eq!(Timestamp::from_iso8601(iso), None, "{iso}");
        }
    }

    proptest! {
        #[test]
        fn iso8601_dates_are_valid_and_count_back_to_the_same_day(days in 0u64..3_000_000) {
            let (year, month, day) = civil_from_days(days);
            prop_assert!((1..=12).contains(&month) && (1..=31).contains(&day));
            prop_assert_eq!(days_from_civil(year, month, day), days);
            let next = civil_from_days(days + 1);
            prop_assert!(next > (year, month, day));
        }

        #[test]
        fn what_it_writes_reads_back(millis in 0u64..253_402_300_800_000) {
            let time = Timestamp::from_millis(millis);
            prop_assert_eq!(Timestamp::from_iso8601(&time.to_iso8601()), Some(time));
        }

        #[test]
        fn adding_then_measuring_returns_the_duration(start in 0u64..1 << 62, ms in 0u64..1 << 62) {
            let t = Timestamp::from_millis(start);
            let later = t.saturating_add(Duration::from_millis(ms));
            prop_assert!(later >= t);
            prop_assert_eq!(later.saturating_since(t), Duration::from_millis(ms));
            prop_assert_eq!(later.as_millis(), start + ms);
        }
    }
}
