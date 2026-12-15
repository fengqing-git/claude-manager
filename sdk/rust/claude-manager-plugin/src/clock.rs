//! The time. `std::time::SystemTime::now()` does not work in a plugin; these do.

use std::time::{Duration, SystemTime};

use crate::bindings::claude_manager::plugin::clock as host;
use crate::plugin_traits::unless_stopping;

/// Milliseconds since 1970-01-01 00:00 UTC.
pub fn now_ms() -> u64 {
    host::now()
}

pub fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_millis(now_ms())
}

/// Returns once `duration` has passed, or at once when the plugin is stopping: check
/// [`stopping`](crate::stopping) after it.
pub async fn sleep(duration: Duration) {
    let ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    unless_stopping(host::sleep(ms)).await;
}

/// A `timestamp` of the API, such as `2026-12-12T09:30:00Z`, in milliseconds since 1970-01-01
/// 00:00 UTC. `None` when it is not one.
pub fn parse_timestamp(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let number = |range: std::ops::Range<usize>| -> Option<u64> {
        let digits = bytes.get(range)?;
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| digits.iter().fold(0, |n, d| n * 10 + u64::from(d - b'0')))
    };
    let separators = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    if separators
        .iter()
        .any(|&(at, byte)| bytes.get(at) != Some(&byte))
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
    {
        return None;
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut rest = &text[19..];
    let mut ms = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let padded = format!("{:0<3}", &fraction[..digits.min(3)]);
        ms = padded.parse::<u64>().ok()?;
        rest = &fraction[digits..];
    }
    let offset_minutes: i64 = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let offset = rest.get(1..)?.as_bytes();
            if offset.len() != 5 || offset[2] != b':' {
                return None;
            }
            let hours = i64::from(
                (offset[0] as char).to_digit(10)? * 10 + (offset[1] as char).to_digit(10)?,
            );
            let minutes = i64::from(
                (offset[3] as char).to_digit(10)? * 10 + (offset[4] as char).to_digit(10)?,
            );
            sign * (hours * 60 + minutes)
        }
    };
    let days = days_from_civil(year as i64, month as i64, day as i64);
    let seconds =
        days * 86_400 + (hour * 3_600 + minute * 60 + second.min(59)) as i64 - offset_minutes * 60;
    u64::try_from(seconds)
        .ok()
        .map(|seconds| seconds * 1_000 + ms)
}

/// Milliseconds since 1970-01-01 00:00 UTC as a `timestamp` of the API, such as
/// `2026-12-12T09:30:00Z`.
pub fn timestamp(ms: u64) -> String {
    let seconds = ms / 1_000;
    let (days, of_day) = ((seconds / 86_400) as i64, seconds % 86_400);
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (of_day / 3_600, of_day / 60 % 60, of_day % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn days_in_month(year: u64, month: u64) -> u64 {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Howard Hinnant's algorithms for the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_round_trip() {
        for (text, ms) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2026-12-12T09:30:00Z", 1_797_067_800_000),
            ("2028-02-29T23:59:59Z", 1_835_481_599_000),
        ] {
            assert_eq!(parse_timestamp(text), Some(ms), "{text}");
            assert_eq!(timestamp(ms), text);
        }
        assert_eq!(
            parse_timestamp("2026-12-12T09:30:00.25Z"),
            Some(1_797_067_800_250)
        );
        assert_eq!(
            parse_timestamp("2026-12-12T18:30:00+09:00"),
            Some(1_797_067_800_000)
        );
        for bad in [
            "",
            "2026-12-12",
            "2026-13-01T00:00:00Z",
            "2027-02-29T00:00:00Z",
            "2026-12-12T09:30:00",
        ] {
            assert_eq!(parse_timestamp(bad), None, "{bad}");
        }
    }
}
