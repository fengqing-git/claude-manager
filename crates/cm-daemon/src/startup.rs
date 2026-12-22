//! Housekeeping before the daemon serves anything. Blocking.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_platform::Paths;
#[cfg(unix)]
use cm_platform::raise_open_file_limit;

use crate::children::ChildRegistry;
use crate::errors::Chain;
use crate::handlers::instances::erase;
use crate::state_file::{self, DaemonState};

/// How long a leftover process from a crashed daemon gets to exit after SIGTERM.
const ORPHAN_GRACE: Duration = Duration::from_secs(3);

/// Returns how the previous daemon ended. Marks this run as not yet shut down cleanly, stops
/// processes the previous daemon left behind, and clears `run/` (except the lock).
pub(crate) fn prepare(paths: &Paths) -> io::Result<DaemonState> {
    #[cfg(unix)]
    match raise_open_file_limit() {
        Ok(limit) => tracing::debug!(limit, "raised the open file limit"),
        Err(error) => tracing::warn!(error = %Chain(&error), "could not raise the open file limit"),
    }
    let previous = state_file::previous_run(&paths.daemon_state());
    if !previous.clean_shutdown {
        tracing::warn!("the previous daemon stopped unexpectedly");
    } else if previous.stopped_for_update {
        tracing::info!("the previous daemon stopped its accounts for an update");
    }
    state_file::write(&paths.daemon_state(), DaemonState::default())?;
    ChildRegistry::new(paths.pids_dir()).stop_all(ORPHAN_GRACE);
    clear_run_dir(paths)?;
    std::fs::write(paths.pid_file(), format!("{}\n", std::process::id()))?;
    Ok(previous)
}

fn clear_run_dir(paths: &Paths) -> io::Result<()> {
    let lock = paths.lock_file();
    for entry in std::fs::read_dir(paths.run_dir())? {
        let path = entry?.path();
        if path == lock {
            continue;
        }
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
                .and_then(|()| cm_platform::create_private_dir(&path).map_err(io::Error::other))
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(error) = removed {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "could not clear a runtime file");
        }
    }
    Ok(())
}

/// Erases everything in the trash but `kept`.
pub(crate) fn purge_trash(trash: &Path, kept: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(trash) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if kept.contains(&path) {
            continue;
        }
        if path.is_dir() {
            erase(&path);
        } else if let Err(error) = std::fs::remove_file(&path) {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "could not erase a trashed file");
        }
    }
}
