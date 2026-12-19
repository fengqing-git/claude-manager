//! The folders being deleted on this computer, one at a time per repository, each in turn on a
//! thread of its own (`spawn_blocking`) so that nothing else waits for it.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{Folder, Target, remove, report};

/// The waits between tries while something holds a file (on Windows a program or an antivirus
/// scan), about five seconds in all; what is still held then stays for the next clean-up.
const PAUSES: [Duration; 4] = if cfg!(test) {
    [Duration::from_millis(10); 4]
} else {
    [
        Duration::from_millis(500),
        Duration::from_millis(1000),
        Duration::from_millis(1500),
        Duration::from_millis(2000),
    ]
};

/// The folders being deleted, by the worktrees' folder of their repository.
#[derive(Default)]
pub(crate) struct Clearing {
    lines: Arc<Mutex<HashMap<PathBuf, Line>>>,
    is_stopped: Arc<AtomicBool>,
}

/// One repository's: the folder being deleted now, then those that wait.
#[derive(Debug, PartialEq, Eq)]
struct Line {
    now: Target,
    next: VecDeque<Target>,
}

impl Line {
    fn holds(&self, target: &Target) -> bool {
        self.now == *target || self.next.contains(target)
    }
}

fn locked(lines: &Mutex<HashMap<PathBuf, Line>>) -> MutexGuard<'_, HashMap<PathBuf, Line>> {
    // Each change leaves the lines whole, even if a holder panicked.
    lines.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Clearing {
    /// The daemon is closing: what is being deleted stops before its next file, and the rest
    /// stays for a clean-up after it starts again.
    pub(crate) fn stop(&self) {
        self.is_stopped.store(true, Ordering::Release);
    }

    /// Whether `target` in `worktrees` is being deleted here, or waits to be.
    pub(super) fn has(&self, worktrees: &Path, target: &Target) -> bool {
        locked(&self.lines)
            .get(worktrees)
            .is_some_and(|line| line.holds(target))
    }

    /// Deletes `target` in `worktrees` in the background, once what is ahead of it there is.
    pub(super) fn start(&self, worktrees: PathBuf, target: Target) {
        if !join(&mut locked(&self.lines), &worktrees, target.clone()) {
            return;
        }
        let (lines, is_stopped) = (Arc::clone(&self.lines), Arc::clone(&self.is_stopped));
        tokio::task::spawn_blocking(move || {
            let _left = Leaving {
                lines: Arc::clone(&lines),
                worktrees: worktrees.clone(),
            };
            let is_stopped = || is_stopped.load(Ordering::Acquire);
            let mut target = target;
            loop {
                let outcome = remove::clear::<Folder>(&worktrees, &target, &PAUSES, &is_stopped);
                report(&outcome);
                match next(&mut locked(&lines), &worktrees, is_stopped()) {
                    Some(next) => target = next,
                    None => return,
                }
            }
        });
    }
}

/// Puts `target` in the line of `worktrees`, unless it is in it already; whether the line is
/// new, and wants a thread to go through it.
fn join(lines: &mut HashMap<PathBuf, Line>, worktrees: &Path, target: Target) -> bool {
    match lines.get_mut(worktrees) {
        Some(line) => {
            if !line.holds(&target) {
                line.next.push_back(target);
            }
            false
        }
        None => {
            let line = Line {
                now: target,
                next: VecDeque::new(),
            };
            lines.insert(worktrees.to_owned(), line);
            true
        }
    }
}

/// The folder to delete after the one just done, which leaves the line; none, and the line
/// ends, when nothing waits or the daemon is closing.
fn next(lines: &mut HashMap<PathBuf, Line>, worktrees: &Path, is_stopped: bool) -> Option<Target> {
    let line = lines.get_mut(worktrees)?;
    match line.next.pop_front() {
        Some(next) if !is_stopped => {
            line.now = next.clone();
            Some(next)
        }
        _ => {
            lines.remove(worktrees);
            None
        }
    }
}

/// Ends a line whose thread panicked, so that the repository's next clean-up starts another.
struct Leaving {
    lines: Arc<Mutex<HashMap<PathBuf, Line>>>,
    worktrees: PathBuf,
}

impl Drop for Leaving {
    fn drop(&mut self) {
        if std::thread::panicking() {
            locked(&self.lines).remove(&self.worktrees);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(name: &str) -> Target {
        Target::named(name).unwrap()
    }

    #[test]
    fn one_folder_is_deleted_at_a_time_per_repository_and_none_twice() {
        let mut lines = HashMap::new();
        let (one, two) = (Path::new("/r/one"), Path::new("/r/two"));
        let first = target(".cm-task-gone.cm-a-t0001.0a1b2c");
        let second = target(".cm-task-aside.cm-b-t0002.0d0e0f");
        assert!(
            join(&mut lines, one, first.clone()),
            "a thread goes through it"
        );
        assert!(
            !join(&mut lines, one, second.clone()),
            "it waits for the first"
        );
        assert!(
            !join(&mut lines, one, first.clone()),
            "being deleted already"
        );
        assert!(!join(&mut lines, one, second.clone()), "waiting already");
        assert!(
            join(&mut lines, two, first.clone()),
            "another repository's own"
        );
        assert_eq!(lines[one].next.len(), 1);
        assert_eq!(lines[one].next.front(), Some(&second));

        assert_eq!(next(&mut lines, one, false), Some(second.clone()));
        assert_eq!(lines[one].now, second);
        assert_eq!(next(&mut lines, one, false), None);
        assert!(
            !lines.contains_key(one),
            "the line ends with its last folder"
        );
        assert!(join(&mut lines, one, first.clone()), "and a new one begins");

        join(&mut lines, two, second);
        assert_eq!(next(&mut lines, two, true), None, "the daemon is closing");
        assert!(!lines.contains_key(two));
    }
}
