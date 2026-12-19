//! The Mac: a daemon this app started is its child, whose exit status cm-platform's reaper
//! keeps. Of any other, only whether its process is still there can be known.

use std::time::{Duration, Instant};

use cm_platform::{ProcessIdentity, ReapedChild};

use super::{Exit, Fate};

const POLL_INTERVAL: Duration = Duration::from_millis(20);

pub(super) struct Process {
    pid: u32,
    /// Whether the reaper waits for it, as for a child of this app.
    is_child: bool,
    /// Who it was while connected, so that a reused process id is not taken for it.
    identity: Option<ProcessIdentity>,
}

impl Process {
    pub(super) fn open(pid: u32) -> Self {
        Self {
            pid,
            is_child: cm_platform::reaped_child(pid) == Some(ReapedChild::Running),
            identity: ProcessIdentity::of(pid).ok().flatten(),
        }
    }

    /// Waits up to `wait` for the process to end; blocks.
    pub(super) fn fate(&self, wait: Duration) -> Fate {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(fate) = self.end() {
                return fate;
            }
            if Instant::now() >= deadline {
                return Fate::Running;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    /// How it ended, or `None` while it runs.
    fn end(&self) -> Option<Fate> {
        if self.is_child {
            match cm_platform::reaped_child(self.pid) {
                Some(ReapedChild::Running) => return None,
                Some(ReapedChild::Ended(exit)) => return Some(Fate::Exited(Exit::Unix(exit))),
                // Forgotten already: whether it runs is all that is left.
                None => {}
            }
        }
        let Some(identity) = &self.identity else {
            return Some(Fate::Unknown);
        };
        match ProcessIdentity::of(self.pid) {
            Ok(Some(current)) if current.is_same_process(identity) => None,
            Ok(_) => Some(Fate::Gone),
            Err(_) => Some(Fate::Unknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::process::Command;

    use cm_platform::ChildExit;

    use super::*;

    #[test]
    fn a_child_of_the_app_tells_how_it_ended() {
        let args = [OsStr::new("-c"), OsStr::new("/bin/sleep 0.2; exit 7")];
        let pid = cm_platform::spawn_detached(Path::new("/bin/sh"), &args, |_| false).unwrap();
        cm_platform::reap_in_background(pid);
        let watch = Process::open(pid);
        assert_eq!(
            watch.fate(Duration::from_secs(5)),
            Fate::Exited(Exit::Unix(ChildExit::Code(7)))
        );
    }

    #[test]
    fn another_process_is_only_seen_gone() {
        let mut other = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let watch = Process::open(other.id());
        assert_eq!(watch.fate(Duration::from_millis(100)), Fate::Running);
        other.kill().unwrap();
        // Left unreaped, a zombie, which no longer counts as running.
        assert_eq!(watch.fate(Duration::from_secs(5)), Fate::Gone);
        other.wait().unwrap();
    }

    #[test]
    fn a_process_that_cannot_be_read_is_unknown() {
        assert_eq!(
            Process::open(u32::MAX).fate(Duration::from_millis(100)),
            Fate::Unknown
        );
    }
}
