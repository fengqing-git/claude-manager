//! When a phone's notifications say that they were made. By that and their collapse id a phone
//! knows them: one made when the last one there was is that one come again, and makes no second
//! sound; one made before it is old and never shown. So each says a later time than the last,
//! also where the clock was set back meanwhile, unless it is to be taken for that one.

use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

use crate::remote::secrets::PhoneId;

/// How long the last one's time is known: longer than any goes as the same one again.
const KNOWN_FOR: Duration = Duration::from_secs(60 * 60);
/// A clock set back by more than this was wrong before, and what it said then counts for nothing.
const SET_BACK_MILLIS: u64 = 10 * 60 * 1000;

#[derive(Default)]
pub(crate) struct Made {
    /// The last one's under each of a phone's tags, in milliseconds, and when that went.
    last: HashMap<(PhoneId, String), (u64, Instant)>,
}

impl Made {
    /// When the one that goes to `phone` under `tag` now says that it was made, where the clock
    /// says `clock`: at the last one's time if that is the `same`, else later.
    pub(crate) fn at(
        &mut self,
        phone: PhoneId,
        tag: &str,
        same: Option<u64>,
        clock: u64,
        now: Instant,
    ) -> u64 {
        self.last
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < KNOWN_FOR);
        let slot = (phone, tag.to_owned());
        let made = match self.last.get(&slot) {
            Some((last, _)) if same == Some(*last) => *last,
            Some((last, _)) if *last >= clock && last - clock < SET_BACK_MILLIS => last + 1,
            _ => clock,
        };
        self.last.insert(slot, (made, now));
        made
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.last.retain(|(of, _), _| *of != phone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOCK: u64 = 1_795_000_000_000;

    #[test]
    fn each_says_a_later_time_than_the_last_one_there_unless_it_is_the_same() {
        let (start, phone) = (Instant::now(), PhoneId::from_bytes([1; 16]));
        let mut made = Made::default();
        let mut at = |tag, same, clock| made.at(phone, tag, same, clock, start);
        assert_eq!(at("a", None, CLOCK), CLOCK);
        // Within the same millisecond, and with the clock set back by some minutes.
        assert_eq!(at("a", None, CLOCK), CLOCK + 1);
        assert_eq!(at("a", None, CLOCK - 9 * 60 * 1000), CLOCK + 2);
        assert_eq!(at("b", None, CLOCK - 7), CLOCK - 7, "each tag by itself");
        // The same again, whatever the clock says; not one before the last.
        assert_eq!(at("a", Some(CLOCK + 2), CLOCK + 90), CLOCK + 2);
        assert_eq!(at("a", Some(CLOCK), CLOCK + 90), CLOCK + 90);
        assert_eq!(at("a", Some(CLOCK), CLOCK + 90), CLOCK + 91);
        // It was far ahead before: a phone would take none that says so.
        let right = CLOCK - 60 * 60 * 1000;
        assert_eq!(at("a", None, right), right);
    }

    #[test]
    fn it_is_known_for_an_hour_and_not_of_a_phone_that_is_gone() {
        let (start, phone) = (Instant::now(), PhoneId::from_bytes([1; 16]));
        let mut made = Made::default();
        made.at(phone, "a", None, CLOCK, start);
        let later = start + KNOWN_FOR - Duration::from_secs(1);
        assert_eq!(made.at(phone, "a", Some(CLOCK), 7, later), CLOCK);
        assert_eq!(made.at(phone, "a", None, 7, later + KNOWN_FOR), 7);
        made.forget(phone);
        assert_eq!(made.at(phone, "a", None, 7, later + KNOWN_FOR), 7);
    }
}
