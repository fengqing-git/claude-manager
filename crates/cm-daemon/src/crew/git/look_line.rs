//! Turns to have git look through every file of a worktree (`looks.rs`), in one sandbox: a
//! worktree by one at a time, [`MAX_AT_ONCE`] worktrees at once, first those someone waits for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;

const MAX_AT_ONCE: usize = 2;
/// Of those, the ones nobody waits for: they never take every turn there is.
const MAX_IN_BACKGROUND: usize = 1;

/// Whether someone waits for what git finds; those go first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::crew) enum Urgency {
    /// A merge, a person or a member.
    Waited,
    Background,
}

/// Who has a turn now and who waits for one; every change is told to the waiting.
#[derive(Default)]
pub(super) struct Line {
    places: Mutex<Places>,
    moved: watch::Sender<u64>,
}

/// Its order is the line's.
type Ticket = (Urgency, u64);

#[derive(Default)]
struct Places {
    next: u64,
    looking: Vec<(Ticket, PathBuf)>,
    waiting: BTreeMap<Ticket, PathBuf>,
}

impl Places {
    /// Whether `ticket` is due: everyone in the line takes a free turn in order, but one whose
    /// worktree is busy, or that is one too many in the background, lets those behind it go.
    fn is_due(&self, ticket: Ticket) -> bool {
        let mut busy: Vec<&Path> = self.looking.iter().map(|(_, at)| at.as_path()).collect();
        let mut free = MAX_AT_ONCE.saturating_sub(busy.len());
        let is_background = |(urgency, _): &Ticket| *urgency == Urgency::Background;
        let mut background = self
            .looking
            .iter()
            .filter(|(ticket, _)| is_background(ticket))
            .count();
        for (waiter, worktree) in &self.waiting {
            if free == 0 {
                return false;
            }
            let is_held = busy.contains(&worktree.as_path())
                || (is_background(waiter) && background >= MAX_IN_BACKGROUND);
            if *waiter == ticket {
                return !is_held;
            }
            if !is_held {
                busy.push(worktree);
                free -= 1;
                background += usize::from(is_background(waiter));
            }
        }
        false
    }
}

impl Line {
    fn places(&self) -> MutexGuard<'_, Places> {
        // Each change leaves the line consistent, even if a holder panicked.
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.places().waiting.len()
    }

    fn tell(&self) {
        self.moved
            .send_modify(|moves| *moves = moves.wrapping_add(1));
    }

    fn join(self: &Arc<Self>, worktree: &Path, urgency: Urgency) -> Place {
        let moves = self.moved.subscribe();
        let mut places = self.places();
        let ticket = (urgency, places.next);
        places.next += 1;
        places.waiting.insert(ticket, worktree.to_owned());
        drop(places);
        Place {
            line: Arc::clone(self),
            ticket,
            moves,
        }
    }

    /// The turn to have git look through `worktree`, however long the line. Whoever has one
    /// asks for no other until it is over, nor waits for whoever may wait for one.
    pub(super) async fn turn(self: &Arc<Self>, worktree: &Path, urgency: Urgency) -> Turn {
        let mut place = self.join(worktree, urgency);
        loop {
            if place.take() {
                return Turn { _place: place };
            }
            // The sender lives as long as the line, which the place holds.
            let _ = place.moves.changed().await;
        }
    }
}

/// A place in the line, then a turn; dropped, it leaves either.
struct Place {
    line: Arc<Line>,
    ticket: Ticket,
    moves: watch::Receiver<u64>,
}

impl Place {
    fn take(&self) -> bool {
        let mut places = self.line.places();
        if !places.is_due(self.ticket) {
            return false;
        }
        let Some(worktree) = places.waiting.remove(&self.ticket) else {
            return false;
        };
        places.looking.push((self.ticket, worktree));
        true
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut places = self.line.places();
        places.waiting.remove(&self.ticket);
        places.looking.retain(|(ticket, _)| *ticket != self.ticket);
        drop(places);
        self.line.tell();
    }
}

/// The right to have git look through one worktree, while it lives.
pub(super) struct Turn {
    _place: Place,
}

#[cfg(test)]
mod tests {
    use futures::FutureExt;

    use super::Urgency::{Background, Waited};
    use super::*;

    fn line() -> Arc<Line> {
        Arc::default()
    }

    /// The turn it has at once.
    fn turn(line: &Arc<Line>, worktree: &str, urgency: Urgency) -> Turn {
        line.turn(Path::new(worktree), urgency)
            .now_or_never()
            .unwrap_or_else(|| panic!("{worktree} has its turn at once"))
    }

    fn waiting(line: &Arc<Line>, worktree: &str, urgency: Urgency) -> Place {
        let place = line.join(Path::new(worktree), urgency);
        assert!(!place.take(), "{worktree} waits");
        place
    }

    #[test]
    fn only_a_few_worktrees_are_looked_through_at_once() {
        let line = line();
        let first = turn(&line, "/w/one", Waited);
        let _second = turn(&line, "/w/two", Waited);
        let third = waiting(&line, "/w/three", Waited);
        let fourth = waiting(&line, "/w/four", Waited);
        drop(first);
        assert!(!fourth.take(), "behind the third");
        assert!(third.take());
        assert!(!fourth.take());
    }

    #[test]
    fn whoever_someone_waits_for_goes_first_and_never_finds_all_turns_taken_in_the_background() {
        let line = line();
        let background = turn(&line, "/w/one", Background);
        let earlier = waiting(&line, "/w/two", Background);
        let merge = turn(&line, "/w/three", Waited);
        let later = waiting(&line, "/w/four", Waited);
        drop(background);
        assert!(!earlier.take(), "it came first, but nobody waits for it");
        assert!(later.take());
        drop(merge);
        assert!(earlier.take());
    }

    #[test]
    fn a_worktree_is_looked_through_by_one_at_a_time_and_holds_up_no_other() {
        let line = line();
        let first = turn(&line, "/w/one", Background);
        let same = waiting(&line, "/w/one", Waited);
        let other = turn(&line, "/w/two", Waited);
        drop(other);
        assert!(!same.take(), "it is still looked through");
        drop(first);
        assert!(same.take());
    }

    #[tokio::test]
    async fn one_that_stops_waiting_leaves_the_line_and_the_next_hears_of_it() {
        let line = line();
        let first = turn(&line, "/w/one", Waited);
        let second = turn(&line, "/w/two", Waited);
        let gone = waiting(&line, "/w/three", Waited);
        let next = tokio::spawn({
            let line = Arc::clone(&line);
            async move { line.turn(Path::new("/w/four"), Background).await }
        });
        tokio::task::yield_now().await;
        drop(first);
        drop(gone);
        let _next = tokio::time::timeout(std::time::Duration::from_secs(5), next)
            .await
            .expect("it hears that a turn is free")
            .unwrap();
        drop(second);
    }
}
