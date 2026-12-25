use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer};

const SECONDS_PER_DAY: i64 = 86_400;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A moment the platform names: RFC 3339 with any offset, or an HTTP date as a `Date` header carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    since_epoch: Duration,
}

/// A calendar date and a time of day, before it is placed on the line of seconds.
struct Civil {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

/// A time of day as written, and its offset east of UTC in seconds.
struct Zoned<'a> {
    clock: &'a str,
    offset_seconds: i64,
}

impl Timestamp {
    /// RFC 3339: `2026-01-31T12:00:00Z`, `2026-01-31t12:00:00.5+02:00`, any fraction, any offset.
    pub fn parse(text: &str) -> Option<Self> {
        let (date, time) = text.split_once(['T', 't', ' '])?;
        let zoned = Self::zoned(time)?;
        let mut date_fields = date.splitn(3, '-');
        let (clock, fraction) = match zoned.clock.split_once('.') {
            Some((clock, fraction)) => (clock, Some(fraction)),
            None => (zoned.clock, None),
        };
        let mut clock_fields = clock.splitn(3, ':');
        let civil = Civil {
            year: Self::number(date_fields.next()?, 4)?,
            month: Self::number(date_fields.next()?, 2)?,
            day: Self::number(date_fields.next()?, 2)?,
            hour: Self::number(clock_fields.next()?, 2)?,
            minute: Self::number(clock_fields.next()?, 2)?,
            second: Self::number(clock_fields.next()?, 2)?,
        };
        let nanos = match fraction {
            None => 0,
            Some(digits) => Self::nanos(digits)?,
        };
        Self::at(&civil, nanos, zoned.offset_seconds)
    }

    /// An HTTP date in its fixed form: `Sun, 06 Nov 1994 08:49:37 GMT`.
    pub fn parse_http_date(text: &str) -> Option<Self> {
        let (_, rest) = text.split_once(", ")?;
        let mut fields = rest.split(' ');
        let day = Self::number(fields.next()?, 2)?;
        let month_name = fields.next()?;
        let month = MONTHS.iter().position(|name| *name == month_name)?;
        let year = Self::number(fields.next()?, 4)?;
        let mut clock = fields.next()?.splitn(3, ':');
        let civil = Civil {
            year,
            month: i64::try_from(month).ok()? + 1,
            day,
            hour: Self::number(clock.next()?, 2)?,
            minute: Self::number(clock.next()?, 2)?,
            second: Self::number(clock.next()?, 2)?,
        };
        if fields.next()? != "GMT" || fields.next().is_some() {
            return None;
        }
        Self::at(&civil, 0, 0)
    }

    /// How long until this moment by this machine's clock; nothing once it has passed.
    pub fn remaining(&self) -> Duration {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO);
        self.since_epoch.saturating_sub(now)
    }

    /// How long after `earlier` this moment is; nothing when it is not after it.
    pub const fn since(&self, earlier: &Self) -> Duration {
        self.since_epoch.saturating_sub(earlier.since_epoch)
    }

    /// The time of day and its offset: `Z`, or `+hh:mm` and `-hh:mm`.
    fn zoned(time: &str) -> Option<Zoned<'_>> {
        if let Some(clock) = time.strip_suffix(['Z', 'z']) {
            return Some(Zoned {
                clock,
                offset_seconds: 0,
            });
        }
        let sign_at = time.len().checked_sub(6)?;
        let (clock, offset) = time.split_at_checked(sign_at)?;
        let sign = match offset.as_bytes().first()? {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let (hours, minutes) = offset.get(1..)?.split_once(':')?;
        let hours = Self::number(hours, 2)?;
        let minutes = Self::number(minutes, 2)?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        Some(Zoned {
            clock,
            offset_seconds: sign * (hours * 3600 + minutes * 60),
        })
    }

    fn at(civil: &Civil, nanos: u32, offset_seconds: i64) -> Option<Self> {
        let valid = (1..=12).contains(&civil.month)
            && (1..=Self::days_in_month(civil.year, civil.month)).contains(&civil.day)
            && civil.hour < 24
            && civil.minute < 60
            && civil.second < 61;
        if !valid {
            return None;
        }
        let seconds = Self::days_since_epoch(civil) * SECONDS_PER_DAY
            + civil.hour * 3600
            + civil.minute * 60
            + civil.second
            - offset_seconds;
        Some(Self {
            since_epoch: Duration::new(u64::try_from(seconds).ok()?, nanos),
        })
    }

    fn number(digits: &str, width: usize) -> Option<i64> {
        if digits.len() != width || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()
    }

    /// Up to nine digits of a second; more are refused rather than rounded.
    fn nanos(digits: &str) -> Option<u32> {
        if digits.is_empty()
            || digits.len() > 9
            || !digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let value: u32 = digits.parse().ok()?;
        let scale = 9 - u32::try_from(digits.len()).ok()?;
        value.checked_mul(10_u32.pow(scale))
    }

    const fn days_in_month(year: i64, month: i64) -> i64 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// Days from 1970-01-01 to a date of the proleptic Gregorian calendar.
    const fn days_since_epoch(civil: &Civil) -> i64 {
        let shifted = if civil.month <= 2 {
            civil.year - 1
        } else {
            civil.year
        };
        let era = shifted.div_euclid(400);
        let year_of_era = shifted - era * 400;
        let month_from_march = (civil.month + 9) % 12;
        let day_of_year = (153 * month_from_march + 2) / 5 + civil.day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom("not an RFC 3339 time"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(text: &str) -> Option<u64> {
        Timestamp::parse(text).map(|moment| moment.since_epoch.as_secs())
    }

    #[test]
    fn a_utc_time_is_counted_from_the_epoch() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(seconds("2024-02-29T23:59:59Z"), Some(1_709_251_199));
        assert_eq!(seconds("2026-12-18T10:30:00.123456Z"), Some(1_797_589_800));
        assert_eq!(seconds("2026-12-18t10:30:00+00:00"), Some(1_797_589_800));
        assert_eq!(seconds("2026-12-18T12:30:00+02:00"), Some(1_797_589_800));
        assert_eq!(seconds("2026-12-18T05:00:00-05:30"), Some(1_797_589_800));
        assert_eq!(seconds("2026-12-18 10:30:00Z"), Some(1_797_589_800));
    }

    #[test]
    fn a_fraction_is_kept_to_the_nanosecond() {
        let moment = Timestamp::parse("2026-12-18T10:30:00.5Z");
        assert_eq!(
            moment.map(|moment| moment.since_epoch.subsec_nanos()),
            Some(500_000_000)
        );
    }

    #[test]
    fn anything_else_is_not_a_timestamp() {
        for text in [
            "",
            "2026-12-18T10:30:00+2:00",
            "2026-12-18T10:30:00",
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-12-18T24:00:00Z",
            "26-12-18T10:30:00Z",
            "2026-12-18T10:30:00.Z",
            "1969-12-31T23:59:59Z",
        ] {
            assert_eq!(Timestamp::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_moment_long_past_has_nothing_remaining() {
        assert_eq!(
            Timestamp::parse("1970-01-01T00:00:00Z").map(|moment| moment.remaining()),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn an_http_date_is_read_in_its_fixed_form() {
        let date = Timestamp::parse_http_date("Fri, 18 Dec 2026 10:30:00 GMT");
        assert_eq!(
            date.map(|date| date.since_epoch.as_secs()),
            Some(1_797_589_800)
        );
        assert_eq!(
            Timestamp::parse_http_date("Friday, 18-Dec-26 10:30:00 GMT"),
            None
        );
        let end = Timestamp::parse("2026-12-18T10:35:00Z");
        let (Some(end), Some(date)) = (end, date) else {
            panic!("a fixture did not parse");
        };
        assert_eq!(end.since(&date), Duration::from_secs(300));
    }
}
