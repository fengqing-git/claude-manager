//! Claude Manager's side of its linked windows: starting the program of each one the daemon
//! lists, and ending them all before the app itself ends.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write as _};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_platform::ProcessIdentity;
use cm_proto::LinkedWindowTarget;
use tauri::{AppHandle, Manager, Runtime};

use super::args::FLAG;

/// What the app tells a linked window's program on its standard input, a line each. When that
/// ends without `QUIT`, the app is gone.
pub(super) const COME_FORWARD: &str = "front";
pub(super) const QUIT: &str = "quit";
/// How long the programs may take to end once the app quits.
const QUIT_PATIENCE: Duration = Duration::from_secs(3);
/// Windows started lately: the daemon lists one until its program has taken it over.
const REMEMBERED: usize = 32;

#[derive(Default)]
pub(crate) struct LinkedWindows(Mutex<Started>);

#[derive(Default)]
struct Started {
    running: HashMap<String, Program>,
    ids: VecDeque<String>,
}

struct Program {
    orders: ChildStdin,
    identity: Option<ProcessIdentity>,
    /// Hears of its end.
    ended: Receiver<()>,
}

impl LinkedWindows {
    fn lock(&self) -> MutexGuard<'_, Started> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lock().running.is_empty()
    }

    /// Whether `id` is new here; it is not from then on.
    fn claim(&self, id: &str) -> bool {
        let mut started = self.lock();
        if started.ids.iter().any(|known| known == id) {
            return false;
        }
        if started.ids.len() >= REMEMBERED {
            started.ids.pop_front();
        }
        started.ids.push_back(id.to_owned());
        true
    }
}

/// Starts the program of every window in `wanted` that has none yet.
pub(crate) fn sync<R: Runtime>(app: &AppHandle<R>, wanted: &[LinkedWindowTarget]) {
    let Some(windows) = app.try_state::<LinkedWindows>() else {
        return;
    };
    for target in wanted {
        if !windows.claim(&target.id) {
            continue;
        }
        // The plugin hears that nothing took the window over.
        if let Err(error) = start(app, &windows, &target.id) {
            tracing::warn!(%error, "could not start a linked window");
        }
    }
}

fn start<R: Runtime>(app: &AppHandle<R>, windows: &LinkedWindows, id: &str) -> io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg(FLAG)
        .arg(id)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cm_platform::spawn_own_program(&mut command)?;
    let pid = child.id();
    let mut orders = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("the program has no standard input"))?;
    if is_in_front(app) {
        // One that has ended already no longer reads it.
        let _ = writeln!(orders, "{COME_FORWARD}").and_then(|()| orders.flush());
    }
    let (end, ended) = mpsc::channel();
    let program = Program {
        orders,
        identity: ProcessIdentity::of(pid).ok().flatten(),
        ended,
    };
    windows.lock().running.insert(id.to_owned(), program);
    tracing::info!(pid, "started a linked window");
    let (app, id) = (app.clone(), id.to_owned());
    std::thread::Builder::new()
        .name("linked-window".to_owned())
        .spawn(move || {
            match child.wait() {
                Ok(status) if status.success() => tracing::info!("a linked window closed"),
                Ok(status) => tracing::warn!(%status, "a linked window's program failed"),
                Err(error) => tracing::warn!(%error, "could not follow a linked window"),
            }
            let _ = end.send(());
            if let Some(windows) = app.try_state::<LinkedWindows>() {
                windows.lock().running.remove(&id);
            }
        })?;
    Ok(())
}

/// Whether the person is in one of the app's windows, so a linked window may come forward.
fn is_in_front<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.webview_windows()
        .values()
        .any(|window| crate::focus::has_focus(&window.as_ref().window()))
}

/// Closes every linked window, as the app is about to end: each program is asked to, and ended
/// when it takes too long. Blocking.
pub(crate) fn end_all<R: Runtime>(app: &AppHandle<R>) {
    let Some(windows) = app.try_state::<LinkedWindows>() else {
        return;
    };
    let mut running: Vec<Program> = windows
        .lock()
        .running
        .drain()
        .map(|(_, program)| program)
        .collect();
    for program in &mut running {
        // One that has ended already no longer reads it.
        let _ = writeln!(program.orders, "{QUIT}").and_then(|()| program.orders.flush());
    }
    let deadline = Instant::now() + QUIT_PATIENCE;
    for program in running {
        let left = deadline.saturating_duration_since(Instant::now());
        if program.ended.recv_timeout(left) == Err(mpsc::RecvTimeoutError::Timeout)
            && let Some(identity) = &program.identity
        {
            tracing::warn!("a linked window did not close in time; ending its program");
            let _ = cm_platform::terminate(identity, Duration::ZERO);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_window_is_started_once_however_often_it_is_listed() {
        let windows = LinkedWindows::default();
        assert!(windows.claim("a"));
        assert!(!windows.claim("a"));
        assert!(windows.claim("b"));
        for number in 0..REMEMBERED {
            assert!(windows.claim(&number.to_string()));
        }
        assert_eq!(windows.lock().ids.len(), REMEMBERED);
        assert!(!windows.claim("5"));
    }
}
