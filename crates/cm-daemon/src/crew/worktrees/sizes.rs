//! The sizes of worktrees, measured in the background one at a time without following a link,
//! each kept for ten minutes.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_platform::{Count, DiskMeter};

const KEPT_FOR: Duration = Duration::from_secs(10 * 60);
/// How long one worktree may take to measure; one that takes longer shows no size.
const PER_WORKTREE: Duration = Duration::from_secs(20);
/// Most sizes remembered.
const MAX_KNOWN: usize = 2000;

#[derive(Default)]
pub(super) struct Sizes {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// None: it could not be measured in full.
    known: HashMap<PathBuf, (Instant, Option<u64>)>,
    waiting: VecDeque<PathBuf>,
    current: Option<PathBuf>,
    is_running: bool,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Sizes {
    /// The sizes known of `paths`, those not known or old being measured now; whether some of
    /// them still are.
    pub(super) fn look(&self, paths: &[PathBuf]) -> (HashMap<PathBuf, u64>, bool) {
        let mut found = HashMap::new();
        let mut state = lock(&self.state);
        if state.known.len() > MAX_KNOWN {
            state.known.retain(|_, (at, _)| at.elapsed() < KEPT_FOR);
        }
        for path in paths {
            let known = state.known.get(path);
            if let Some((_, Some(bytes))) = known {
                found.insert(path.clone(), *bytes);
            }
            let is_fresh = known.is_some_and(|(at, _)| at.elapsed() < KEPT_FOR);
            if !is_fresh && state.current.as_ref() != Some(path) && !state.waiting.contains(path) {
                state.waiting.push_back(path.clone());
            }
        }
        let is_measuring = state
            .waiting
            .iter()
            .chain(&state.current)
            .any(|waiting| paths.contains(waiting));
        if !state.waiting.is_empty() && !state.is_running {
            state.is_running = true;
            let state = Arc::clone(&self.state);
            tokio::task::spawn_blocking(move || measure(&state));
        }
        (found, is_measuring)
    }

    /// What is at `path` changed.
    pub(super) fn forget(&self, path: &PathBuf) {
        lock(&self.state).known.remove(path);
    }
}

fn measure(state: &Mutex<State>) {
    loop {
        let path = {
            let mut state = lock(state);
            state.current = state.waiting.pop_front();
            match &state.current {
                Some(path) => path.clone(),
                None => {
                    state.is_running = false;
                    return;
                }
            }
        };
        let mut meter = DiskMeter::new(PER_WORKTREE);
        let bytes = meter.measure(&path, Count::Allocated);
        let bytes = meter.is_complete().then_some(bytes);
        lock(state).known.insert(path, (Instant::now(), bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sizes_arrive_after_the_first_look() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), vec![0_u8; 100_000]).unwrap();
        let paths = vec![dir.path().to_owned()];
        let sizes = Sizes::default();
        let (found, is_measuring) = sizes.look(&paths);
        assert!(found.is_empty() && is_measuring);
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let (found, is_measuring) = sizes.look(&paths);
            if !is_measuring {
                assert!(found[dir.path()] >= 100_000, "{found:?}");
                return;
            }
        }
        panic!("it was never measured");
    }
}
