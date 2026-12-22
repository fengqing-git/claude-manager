//! When quiet asked for on this computer ends.

use cm_proto::DeskQuiet;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

const HOUR: SignedDuration = SignedDuration::from_hours(1);
const MORNING: i8 = 8;

pub(super) fn ends(until: DeskQuiet, now: Timestamp, zone: &TimeZone) -> Timestamp {
    match until {
        DeskQuiet::Hour => now + HOUR,
        DeskQuiet::Morning => morning(now, zone).unwrap_or(now + HOUR),
    }
}

/// The next 08:00 by the clock on the wall.
fn morning(now: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    let today = now.to_zoned(zone.clone()).date();
    [today, today.tomorrow().ok()?]
        .into_iter()
        .filter_map(|day| {
            let at = day.at(MORNING, 0, 0, 0).to_zoned(zone.clone()).ok()?;
            Some(at.timestamp())
        })
        .find(|at| *at > now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn morning_is_the_next_eight_o_clock_here() {
        let zone = TimeZone::fixed(jiff::tz::offset(8));
        for (now, morning) in [
            ("2026-12-22T15:30:00Z", "2026-12-23T00:00:00Z"),
            ("2026-12-22T18:00:00Z", "2026-12-23T00:00:00Z"),
            ("2026-12-23T00:00:00Z", "2026-12-24T00:00:00Z"),
        ] {
            assert_eq!(
                ends(DeskQuiet::Morning, at(now), &zone),
                at(morning),
                "{now}"
            );
        }
    }

    #[test]
    fn an_hour_is_an_hour() {
        let now = at("2026-12-22T15:30:00Z");
        assert_eq!(
            ends(DeskQuiet::Hour, now, &TimeZone::UTC),
            at("2026-12-22T16:30:00Z")
        );
    }
}
