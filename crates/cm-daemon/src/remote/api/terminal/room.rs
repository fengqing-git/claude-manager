//! How many terminals phones have open on this computer: at most
//! [`MAX_PHONE_TERMINALS`] for each phone across its sessions, and [`MAX_COMPUTER_TERMINALS`] in
//! all, each a copy of a screen the daemon keeps up for the phone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_remote::api::limits::{MAX_COMPUTER_TERMINALS, MAX_PHONE_TERMINALS, TERMINAL_OPEN_LIMIT};
use cm_remote::api::{ApiError, BusyReason};

use super::opening::Opening;
use crate::remote::secrets::PhoneId;

pub(crate) struct Room {
    open: Mutex<HashMap<PhoneId, usize>>,
    /// How long one opening lasts: [`TERMINAL_OPEN_LIMIT`], shorter in tests.
    lasts: Mutex<Duration>,
    /// Every opening, for the app to send a phone away from one.
    openings: Mutex<Vec<(PhoneId, Weak<Opening>)>>,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            open: Mutex::default(),
            lasts: Mutex::new(TERMINAL_OPEN_LIMIT),
            openings: Mutex::default(),
        }
    }
}

/// One terminal's place in the [`Room`]; dropping it frees the place.
pub(crate) struct Seat {
    room: Arc<Room>,
    phone: PhoneId,
}

impl Room {
    fn open(&self) -> MutexGuard<'_, HashMap<PhoneId, usize>> {
        // Plain counts; whole after any panic.
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A place for one more of `phone`'s terminals, unless it or the computer has its fill.
    pub(crate) fn take(self: &Arc<Self>, phone: PhoneId) -> Result<Seat, ApiError> {
        let mut open = self.open();
        let total: usize = open.values().sum();
        let mine = open.get(&phone).copied().unwrap_or(0);
        if total >= MAX_COMPUTER_TERMINALS || mine >= MAX_PHONE_TERMINALS {
            return Err(ApiError::Busy {
                reason: BusyReason::Terminals,
            });
        }
        *open.entry(phone).or_insert(0) += 1;
        Ok(Seat {
            room: Arc::clone(self),
            phone,
        })
    }

    /// `opening` is `phone`'s from now on, until it goes.
    pub(crate) fn opened(&self, phone: PhoneId, opening: &Arc<Opening>) {
        let mut openings = self.openings.lock().unwrap_or_else(PoisonError::into_inner);
        openings.retain(|(_, kept)| kept.strong_count() > 0);
        openings.push((phone, Arc::downgrade(opening)));
    }

    /// Ends each of `phone`'s openings of the terminal of host `host`, as the person at the
    /// computer asked; how many there were.
    pub(crate) fn end_at(&self, phone: PhoneId, host: &str) -> usize {
        let openings: Vec<Arc<Opening>> = self
            .openings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(owner, _)| *owner == phone)
            .filter_map(|(_, opening)| opening.upgrade())
            .filter(|opening| opening.host().id == host)
            .collect();
        for opening in &openings {
            opening.end_on_computer();
        }
        openings.len()
    }

    pub(crate) fn open_limit(&self) -> Duration {
        *self.lasts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Openings from now on last `lasts` at most, never longer than [`TERMINAL_OPEN_LIMIT`].
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn set_open_limit(&self, lasts: Duration) {
        *self.lasts.lock().unwrap_or_else(PoisonError::into_inner) = lasts.min(TERMINAL_OPEN_LIMIT);
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.open().values().sum()
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut open = self.room.open();
        if let Some(count) = open.get_mut(&self.phone) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.remove(&self.phone);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_each_phone_and_the_computer_to_their_limits_and_frees_a_place_once_dropped() {
        let room = Arc::new(Room::default());
        let phones: Vec<PhoneId> = (0..4).map(|_| PhoneId::new_v4()).collect();
        let mut seats = Vec::new();
        for _ in 0..MAX_PHONE_TERMINALS {
            seats.push(room.take(phones[0]).unwrap());
        }
        let busy = ApiError::Busy {
            reason: BusyReason::Terminals,
        };
        assert_eq!(room.take(phones[0]).err(), Some(busy.clone()));
        for phone in &phones[1..] {
            while room.count() < MAX_COMPUTER_TERMINALS && seats.len() < MAX_COMPUTER_TERMINALS {
                match room.take(*phone) {
                    Ok(seat) => seats.push(seat),
                    Err(_) => break,
                }
            }
        }
        assert_eq!(room.count(), MAX_COMPUTER_TERMINALS);
        assert_eq!(room.take(PhoneId::new_v4()).err(), Some(busy));
        seats.remove(0);
        assert!(room.take(phones[0]).is_ok(), "a place came free");
        drop(seats);
        assert_eq!(room.count(), 0);
    }
}
