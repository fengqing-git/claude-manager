//! Folders of this computer that do not answer, as on a network volume that went away, or only
//! after a while.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

/// By the path that is looked at. For the whole process, as the looks are.
static HELD: LazyLock<Mutex<HashMap<PathBuf, Arc<Hold>>>> = LazyLock::new(Mutex::default);

struct Hold {
    state: Mutex<State>,
    released: Condvar,
    /// How long each look takes; until the release when unset.
    delay: Option<Duration>,
}

#[derive(Default)]
struct State {
    looks: usize,
    is_released: bool,
}

/// Holds every look at one folder until it is released, also by dropping this.
pub struct HeldFolder {
    path: PathBuf,
    hold: Arc<Hold>,
}

impl HeldFolder {
    /// A folder that does not answer. `path` is spelled as the runtime was given it.
    pub fn stuck(path: &Path) -> Self {
        Self::new(path, None)
    }

    /// A folder that answers, but takes `delay` for it each time.
    pub fn slow(path: &Path, delay: Duration) -> Self {
        Self::new(path, Some(delay))
    }

    fn new(path: &Path, delay: Option<Duration>) -> Self {
        let hold = Arc::new(Hold {
            state: Mutex::default(),
            released: Condvar::new(),
            delay,
        });
        let path = path.to_owned();
        HELD.lock().unwrap().insert(path.clone(), Arc::clone(&hold));
        Self { path, hold }
    }

    /// How many looks at it have begun.
    pub fn looks(&self) -> usize {
        self.hold.state.lock().unwrap().looks
    }

    /// From now on the folder answers at once, also those who wait already.
    pub fn release(&self) {
        self.hold.state.lock().unwrap().is_released = true;
        self.hold.released.notify_all();
    }
}

impl Drop for HeldFolder {
    fn drop(&mut self) {
        HELD.lock().unwrap().remove(&self.path);
        self.release();
    }
}

/// Called by each look at a folder, on the thread that looks.
pub(crate) fn before_look(path: &Path) {
    let Some(hold) = HELD.lock().unwrap().get(path).cloned() else {
        return;
    };
    let mut state = hold.state.lock().unwrap();
    state.looks += 1;
    let is_held = |state: &mut State| !state.is_released;
    match hold.delay {
        Some(delay) => drop(hold.released.wait_timeout_while(state, delay, is_held)),
        None => drop(hold.released.wait_while(state, is_held)),
    }
}
