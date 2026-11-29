//! Turns to make worktrees, for `worktrees.rs`: one at a time per repository and
//! [`MAX_MAKING`] at once in all of them, oldest first; each waiting task can say where it is.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;

use super::{MAX_MAKING, Times};

/// Turns to make worktrees: one at a time per repository, [`MAX_MAKING`] at once in all; and
/// to clean up in a repository, one at a time, so that one clean-up never takes another's
/// files set aside for left behind (`leftovers.rs`).
pub(in crate::team) struct Worktrees {
    line: Arc<Line>,
    times: Mutex<Times>,
    cleanups: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
}

impl Default for Worktrees {
    fn default() -> Self {
        Self {
            line: Arc::new(Line::new(MAX_MAKING)),
            times: Mutex::default(),
            cleanups: Mutex::default(),
        }
    }
}

/// Who makes a worktree now and who waits, oldest first; every change is told to the waiting.
struct Line {
    places: Mutex<Places>,
    moved: watch::Sender<u64>,
    max_making: usize,
}

#[derive(Default)]
struct Places {
    next_ticket: u64,
    /// The repository of each worktree being made.
    making: Vec<PathBuf>,
    waiting: BTreeMap<u64, PathBuf>,
}

impl Line {
    fn new(max_making: usize) -> Self {
        Self {
            places: Mutex::default(),
            moved: watch::Sender::new(0),
            max_making,
        }
    }

    fn places(&self) -> MutexGuard<'_, Places> {
        // Each change leaves the line consistent, even if a holder panicked.
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        self.moved
            .send_modify(|moves| *moves = moves.wrapping_add(1));
    }

    /// Takes the turn of `ticket` when it is due: walking the line oldest first, each waiter
    /// whose repository is free takes a free place; one whose repository is busy lets those
    /// behind it go to other repositories.
    fn take(&self, places: &mut Places, ticket: u64) -> bool {
        let mut busy: Vec<&Path> = places.making.iter().map(PathBuf::as_path).collect();
        let mut free = self.max_making.saturating_sub(places.making.len());
        let mut is_due = false;
        for (waiter, repository) in &places.waiting {
            if free == 0 {
                break;
            }
            if busy.contains(&repository.as_path()) {
                continue;
            }
            if *waiter == ticket {
                is_due = true;
                break;
            }
            busy.push(repository);
            free -= 1;
        }
        if is_due && let Some(repository) = places.waiting.remove(&ticket) {
            places.making.push(repository);
        }
        is_due
    }

    /// Where `ticket` is in line: what it waits for, and how many worktrees go first.
    fn place(&self, ticket: u64) -> Option<Place> {
        let places = self.places();
        let repository = places.waiting.get(&ticket)?;
        let before = || places.waiting.range(..ticket).map(|(_, other)| other);
        let is_repository =
            places.making.contains(repository) || before().any(|other| other == repository);
        let ahead = if is_repository {
            places
                .making
                .iter()
                .chain(before())
                .filter(|other| *other == repository)
                .count()
        } else {
            places.making.len() + before().count()
        };
        Some(Place {
            is_capacity: !is_repository,
            ahead: u32::try_from(ahead).unwrap_or(u32::MAX),
        })
    }

    fn leave(&self, ticket: u64) {
        if self.places().waiting.remove(&ticket).is_some() {
            self.tell();
        }
    }

    fn finish(&self, repository: &Path) {
        let mut places = self.places();
        if let Some(index) = places.making.iter().position(|other| other == repository) {
            places.making.swap_remove(index);
        }
        drop(places);
        self.tell();
    }
}

/// Where a waiting task is in line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) struct Place {
    /// It waits for the cap on worktrees made at once, not for its own repository.
    pub(in crate::team) is_capacity: bool,
    pub(in crate::team) ahead: u32,
}

/// The right to make a worktree in one repository; counted while it lives.
pub(in crate::team) struct Turn {
    line: Arc<Line>,
    repository: PathBuf,
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.line.finish(&self.repository);
    }
}

/// A place in line; dropped, it leaves the line.
pub(in crate::team) struct Waiting {
    line: Arc<Line>,
    ticket: u64,
    is_in_line: bool,
    repository: PathBuf,
    moves: watch::Receiver<u64>,
}

impl Waiting {
    pub(in crate::team) fn place(&self) -> Option<Place> {
        self.line.place(self.ticket)
    }

    /// The turn once the line moves far enough; `None` when it moved without reaching this
    /// task, so that it can say where it is now.
    pub(in crate::team) async fn next(&mut self) -> Option<Turn> {
        if let Some(turn) = self.try_take() {
            return Some(turn);
        }
        // The sender lives as long as the line, which this holds.
        let _ = self.moves.changed().await;
        self.try_take()
    }

    /// The turn, however long the line.
    #[cfg(test)]
    pub(in crate::team) async fn turn(mut self) -> Turn {
        loop {
            if let Some(turn) = self.next().await {
                return turn;
            }
        }
    }

    fn try_take(&mut self) -> Option<Turn> {
        let mut places = self.line.places();
        if !self.line.take(&mut places, self.ticket) {
            return None;
        }
        drop(places);
        self.is_in_line = false;
        self.line.tell();
        Some(Turn {
            line: Arc::clone(&self.line),
            repository: self.repository.clone(),
        })
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if self.is_in_line {
            self.line.leave(self.ticket);
        }
    }
}

impl Worktrees {
    /// The turn to make a worktree in `repository` now, or a place in line for it.
    pub(in crate::team) fn try_turn(&self, repository: &Path) -> Result<Turn, Waiting> {
        let line = &self.line;
        let mut places = line.places();
        let ticket = places.next_ticket;
        places.next_ticket += 1;
        places.waiting.insert(ticket, repository.to_owned());
        let moves = line.moved.subscribe();
        let is_due = line.take(&mut places, ticket);
        drop(places);
        // Those in line now have one more ahead of them, or behind.
        line.tell();
        if is_due {
            return Ok(Turn {
                line: Arc::clone(line),
                repository: repository.to_owned(),
            });
        }
        Err(Waiting {
            line: Arc::clone(line),
            ticket,
            is_in_line: true,
            repository: repository.to_owned(),
            moves,
        })
    }

    /// The turn to clean up in `repository`, once no other clean-up there has it.
    pub(in crate::team) async fn cleanup(
        &self,
        repository: &Path,
    ) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = Arc::clone(
            self.cleanups
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(repository.to_owned())
                .or_default(),
        );
        turn.lock_owned().await
    }

    /// Worktrees being made now, in every repository.
    pub(in crate::team) fn making(&self) -> usize {
        self.line.places().making.len()
    }

    pub(in crate::team) fn times(&self) -> Times {
        *self.times.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(in crate::team) fn set_times(&self, times: Times) {
        *self.times.lock().unwrap_or_else(PoisonError::into_inner) = times;
    }

    #[cfg(test)]
    fn with_cap(max_making: usize) -> Self {
        Self {
            line: Arc::new(Line::new(max_making)),
            times: Mutex::default(),
            cleanups: Mutex::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(worktrees: &Worktrees, repository: &str) -> Turn {
        worktrees
            .try_turn(Path::new(repository))
            .ok()
            .expect("its turn now")
    }

    fn waiting(worktrees: &Worktrees, repository: &str) -> Waiting {
        let Err(waiting) = worktrees.try_turn(Path::new(repository)) else {
            panic!("{repository} waits");
        };
        waiting
    }

    #[tokio::test]
    async fn one_worktree_is_made_at_a_time_per_repository() {
        let worktrees = Worktrees::default();
        let first = turn(&worktrees, "/r/one");
        let elsewhere = turn(&worktrees, "/r/two");
        assert_eq!(worktrees.making(), 2);
        let waiting = waiting(&worktrees, "/r/one");
        drop(first);
        let second = waiting.turn().await;
        assert_eq!(worktrees.making(), 2);
        drop((second, elsewhere));
        assert_eq!(worktrees.making(), 0);
    }

    #[tokio::test]
    async fn only_a_few_are_made_at_once_in_all_repositories() {
        let worktrees = Worktrees::with_cap(2);
        let first = turn(&worktrees, "/r/one");
        let _second = turn(&worktrees, "/r/two");
        let third = waiting(&worktrees, "/r/three");
        let fourth = waiting(&worktrees, "/r/four");
        assert_eq!(
            third.place(),
            Some(Place {
                is_capacity: true,
                ahead: 2
            })
        );
        assert_eq!(
            fourth.place(),
            Some(Place {
                is_capacity: true,
                ahead: 3
            }),
            "behind the third"
        );
        drop(first);
        let _third = third.turn().await;
        assert_eq!(worktrees.making(), 2);
        assert_eq!(fourth.place().map(|place| place.ahead), Some(2));
    }

    #[tokio::test]
    async fn a_busy_repository_does_not_hold_up_others_behind_it() {
        let worktrees = Worktrees::with_cap(2);
        let first = turn(&worktrees, "/r/one");
        let mut same = waiting(&worktrees, "/r/one");
        assert_eq!(
            same.place(),
            Some(Place {
                is_capacity: false,
                ahead: 1
            })
        );
        let mut later = waiting(&worktrees, "/r/one");
        assert_eq!(later.place().map(|place| place.ahead), Some(2));
        // A slot is free and its repository is: it goes past the two that wait for theirs.
        let other = turn(&worktrees, "/r/two");
        assert_eq!(worktrees.making(), 2);
        drop(other);
        assert!(same.next().await.is_none(), "its repository is still busy");
        drop(first);
        let held = same.next().await.expect("first in line for its repository");
        assert!(later.next().await.is_none());
        assert_eq!(later.place().map(|place| place.ahead), Some(1));
        drop(held);
        assert!(later.next().await.is_some());
    }

    #[tokio::test]
    async fn a_task_that_stops_waiting_leaves_the_line() {
        let worktrees = Worktrees::with_cap(1);
        let first = turn(&worktrees, "/r/one");
        let gone = waiting(&worktrees, "/r/two");
        let mut behind = waiting(&worktrees, "/r/three");
        assert_eq!(behind.place().map(|place| place.ahead), Some(2));
        drop(gone);
        assert_eq!(behind.place().map(|place| place.ahead), Some(1));
        drop(first);
        let turn = behind.next().await;
        assert!(turn.is_some(), "the one that left took nothing");
        assert_eq!(worktrees.making(), 1);
    }
}
