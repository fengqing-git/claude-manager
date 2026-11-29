//! Watching a chat terminal's screen for what a conversation waits for (`stage2.md`, 誰餵它):
//! fed the CLI's output and the terminal's sizes, told which facts are wanted, it reads only
//! those, only from rows it can trust since the last resize, and only once the output has
//! paused, and hands each change over once as an [`Observation`]. It keeps no timer and does
//! no I/O: the caller says what time it is, and asks [`ScreenWatcher::next_poll`] when to poll.

mod facts;
mod interest;
mod typing;

use std::time::{Duration, Instant};

use cm_chat_screen::{Screen, SizeError};

pub use interest::{Interest, ScreenFact};
pub use typing::{TypeRefused, typed_bytes};

use crate::conversation::Observation;
use facts::Facts;

/// The widest and tallest terminal followed (`stage2.md`, 上限與記憶體).
pub const MAX_COLS: u16 = 400;
pub const MAX_ROWS: u16 = 200;
/// As much as a taller xterm pulls back; the parsers never read scrollback.
const SCROLLBACK_ROWS: usize = 200;
/// The output is read once it has paused this long: a frame the CLI writes in pieces is read
/// whole.
pub const QUIET: Duration = Duration::from_millis(50);
/// Output that never pauses is read this long after it started all the same.
pub const MAX_WAIT: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WatchError {
    #[error(transparent)]
    Size(#[from] SizeError),
    #[error("a terminal of {cols}x{rows} is larger than the {MAX_COLS}x{MAX_ROWS} watched")]
    TooLarge { cols: u16, rows: u16 },
}

fn checked(cols: u16, rows: u16) -> Result<(), WatchError> {
    if cols > MAX_COLS || rows > MAX_ROWS {
        return Err(WatchError::TooLarge { cols, rows });
    }
    Ok(())
}

pub struct ScreenWatcher {
    screen: Screen,
    /// The terminal took a size this cannot follow: nothing is read until it takes one it can.
    is_blind: bool,
    /// Resizes so far, and rebuilds: lists of outcomes compare only within one.
    epoch: u64,
    interest: Interest,
    facts: Facts,
    last_output: Option<Instant>,
    /// Since when something changed that no reading has seen.
    unread_since: Option<Instant>,
    /// The model dialog asked for another look then.
    look_again: Option<Instant>,
    untrusted: u64,
}

impl ScreenWatcher {
    pub fn new(cols: u16, rows: u16) -> Result<Self, WatchError> {
        checked(cols, rows)?;
        Ok(Self {
            screen: Screen::with_scrollback(cols, rows, SCROLLBACK_ROWS)?,
            is_blind: false,
            epoch: 0,
            interest: Interest::NONE,
            facts: Facts::default(),
            last_output: None,
            unread_since: None,
            look_again: None,
            untrusted: 0,
        })
    }

    pub fn interest(&self) -> Interest {
        self.interest
    }

    /// How many times a wanted fact went unread because the rows it reads could not be trusted
    /// since a resize, for the runner's count of what the resize risk costs.
    pub fn untrusted_reads(&self) -> u64 {
        self.untrusted
    }

    /// A piece of the CLI's output, cut anywhere.
    pub fn feed(&mut self, now: Instant, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.screen.feed(bytes);
        self.last_output = Some(now);
        self.mark_unread(now);
    }

    /// The terminal took a new size, in order with the output around it. A size past the
    /// limits is refused, and nothing is read until the terminal takes one within them.
    pub fn resize(&mut self, now: Instant, cols: u16, rows: u16) -> Result<(), WatchError> {
        if !self.is_blind && self.screen.size() == (cols, rows) {
            return Ok(());
        }
        let resized = checked(cols, rows)
            .and_then(|()| self.screen.resize(cols, rows).map_err(WatchError::from));
        if let Err(error) = resized {
            self.is_blind = true;
            return Err(error);
        }
        if self.is_blind {
            // What came while the size was not followed is laid out wrong.
            self.screen.distrust();
            self.is_blind = false;
        }
        self.epoch += 1;
        self.mark_unread(now);
        Ok(())
    }

    /// Starts over from a snapshot of the terminal, when the output in between is gone: what it
    /// shows counts as from before a resize until the CLI draws it again.
    pub fn rebuild(
        &mut self,
        now: Instant,
        cols: u16,
        rows: u16,
        snapshot: &[u8],
    ) -> Result<(), WatchError> {
        let rebuilt = checked(cols, rows)
            .and_then(|()| Ok(Screen::with_scrollback(cols, rows, SCROLLBACK_ROWS)?));
        let mut screen = match rebuilt {
            Ok(screen) => screen,
            Err(error) => {
                self.is_blind = true;
                return Err(error);
            }
        };
        screen.feed(snapshot);
        screen.distrust();
        self.screen = screen;
        self.is_blind = false;
        self.epoch += 1;
        self.mark_unread(now);
        Ok(())
    }

    /// The facts the conversation waits for now. One newly wanted is said anew as soon as it
    /// can be read; one no longer wanted is forgotten, and its parser stops running.
    pub fn set_interest(&mut self, now: Instant, interest: Interest) {
        let changed = interest.without(self.interest);
        for fact in ScreenFact::ALL {
            if changed.contains(fact) || !interest.contains(fact) {
                self.facts.forget(fact);
            }
        }
        self.interest = interest;
        if !changed.is_empty() {
            self.mark_unread(now);
        }
        if interest.is_empty() {
            self.unread_since = None;
            self.look_again = None;
        }
    }

    /// When [`ScreenWatcher::poll`] has something to read: none while nothing is waiting.
    pub fn next_poll(&self) -> Option<Instant> {
        let due = self.unread_since.map(|since| {
            let quiet = self.last_output.map_or(since, |output| output + QUIET);
            quiet.max(since).min(since + MAX_WAIT)
        });
        match (due, self.look_again) {
            (Some(due), Some(again)) => Some(due.min(again)),
            (due, again) => due.or(again),
        }
    }

    /// The bottom `rows` of the screen as far as they can be trusted now, as every fact reads
    /// them (`is_fresh_enough` judges a fresh bottom after a resize); none while the size is
    /// not followed. For a reader of the runner's own, outside the facts a conversation wants.
    pub fn trusted_tail(&self, rows: usize, is_fresh_enough: fn(&str) -> bool) -> Option<String> {
        if self.is_blind {
            return None;
        }
        facts::trusted(&self.screen, rows, is_fresh_enough)
    }

    /// When the CLI last printed something.
    pub fn last_output(&self) -> Option<Instant> {
        self.last_output
    }

    /// Reads the wanted facts if it is time to: what changed since they were last said.
    pub fn poll(&mut self, now: Instant) -> Vec<Observation> {
        if self.next_poll().is_none_or(|due| now < due) {
            return Vec::new();
        }
        self.unread_since = None;
        self.look_again = None;
        if self.is_blind || self.interest.is_empty() {
            return Vec::new();
        }
        let read = self
            .facts
            .read(&self.screen, self.interest, now, self.epoch);
        self.look_again = read.look_again;
        self.untrusted += read.untrusted;
        read.observations
    }

    fn mark_unread(&mut self, now: Instant) {
        if !self.interest.is_empty() {
            self.unread_since.get_or_insert(now);
        }
    }
}

#[cfg(test)]
mod tests;
