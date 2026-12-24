//! Looking once a second at what sends git out of guarded folders, while an account can change
//! some folder: no folder's events cover files and links elsewhere. The disk is looked at
//! without holding what the guard knows, so a drive that does not answer holds up no check.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::work::{check_source, refresh_global};
use super::{OUTSIDE_POLL, Shared};
use crate::check::outside::{Key, Looked};

/// How long to wait while no account can change any folder; one that starts ends the wait.
const IDLE: Duration = Duration::from_secs(3600);

/// What a look at the disk is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Subject {
    /// The user's global configuration.
    Global,
    /// Something in a folder that sends git out of it.
    Source(Key),
}

/// Looks until the guard stops.
pub(crate) fn run(shared: &Shared) {
    let is_stopped = || shared.stop.load(Ordering::Relaxed);
    let mut seen = 0;
    while !is_stopped() {
        shared.busy.fetch_add(1, Ordering::SeqCst);
        let is_needed = look(shared, Looked::is_stale);
        shared.busy.fetch_sub(1, Ordering::SeqCst);
        let deadline = Instant::now() + if is_needed { OUTSIDE_POLL } else { IDLE };
        while !is_stopped() && Instant::now() < deadline {
            shared.wake.wait(&mut seen, deadline);
            if !is_needed {
                break;
            }
        }
    }
}

/// Looks at everything once and checks again what `is_stale` finds changed. Says whether to go
/// on looking: whether an account can change some folder.
fn look(
    shared: &Shared,
    is_stale: impl Fn(&Looked, &[PathBuf]) -> bool + Clone + Send + 'static,
) -> bool {
    let (folders, subjects, is_global_due) = {
        let core = shared.core();
        if core
            .folders
            .values()
            .all(|folder| folder.record.epoch.is_none())
        {
            return false;
        }
        let folders: Vec<PathBuf> = core.folders.keys().cloned().collect();
        let global = (Subject::Global, Arc::clone(&core.global.looked));
        let sources = core
            .outside
            .iter()
            .map(|(key, outside)| (Subject::Source(key.clone()), Arc::clone(&outside.looked)));
        let subjects: Vec<_> = std::iter::once(global).chain(sources).collect();
        (folders, subjects, core.global.is_due)
    };
    if is_global_due {
        shared.send(refresh_global(shared, None, None));
    }
    let find_stale =
        move |looked: &Arc<Looked>| is_stale(looked, &folders).then(|| Arc::clone(looked));
    for (subject, stale) in shared.aside.each(subjects, find_stale, &shared.stop) {
        let Some(looked) = stale else {
            continue;
        };
        let reports = match &subject {
            Subject::Global => refresh_global(shared, None, None),
            Subject::Source(key) => check_source(shared, key, &looked),
        };
        shared.send(reports);
    }
    true
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Mutex;
    use std::sync::mpsc::channel;
    use std::thread;

    use super::*;
    use crate::check::outside::{Outside, Source};
    use crate::engine::testing::guard;
    use crate::engine::{Desired, apply};

    #[test]
    fn a_drive_that_does_not_answer_holds_up_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let folder = root.join("shared");
        std::fs::create_dir(&folder).unwrap();
        let shared = guard(&root);
        let writers = vec!["claude1".to_owned()];
        let path = folder.clone();
        apply(&shared, vec![Desired { path, writers }], true);
        let pointer = Source::Pointer(folder.join("app/.git"));
        let key = (folder, pointer);
        shared.core().outside.insert(key, Outside::default());

        let (asked, is_asked) = channel();
        let (answer, answers) = channel::<()>();
        let answers = Arc::new(Mutex::new(answers));
        let hangs = move |_: &Looked, _: &[PathBuf]| {
            asked.send(()).unwrap();
            // Until the test lets it go on.
            let _ = answers.lock().unwrap().recv();
            false
        };
        thread::scope(|scope| {
            let looking = scope.spawn(|| look(&shared, hangs));
            is_asked.recv().unwrap();
            assert!(shared.core.try_lock().is_ok(), "checks go on meanwhile");
            drop(answer);
            assert!(looking.join().unwrap(), "there is a reason to look again");
        });
    }
}
