//! When each state was first seen, and the account's log lines on disk.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_instance::{InstanceEvent, InstanceRuntime, InstanceState};
use parking_lot::Mutex;

pub struct Timeline {
    started: Instant,
    entries: Arc<Mutex<Vec<(Duration, InstanceState)>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Timeline {
    pub fn follow(runtime: &InstanceRuntime) -> Self {
        let started = Instant::now();
        let entries = Arc::new(Mutex::new(Vec::new()));
        let mut state = runtime.state();
        let sink = Arc::clone(&entries);
        let task = tokio::spawn(async move {
            loop {
                let current = state.borrow_and_update().clone();
                sink.lock().push((started.elapsed(), current));
                if state.changed().await.is_err() {
                    return;
                }
            }
        });
        Self {
            started,
            entries,
            task,
        }
    }

    /// Time since the timeline started; the recorder may lag a state change.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// When a state matching `predicate` first appeared.
    pub fn first(&self, predicate: impl Fn(&InstanceState) -> bool) -> Option<Duration> {
        self.entries
            .lock()
            .iter()
            .find(|(_, state)| predicate(state))
            .map(|(at, _)| *at)
    }

    pub fn describe(&self) -> String {
        self.entries
            .lock()
            .iter()
            .map(|(at, state)| format!("{:>7.2}s {state:?}", at.as_secs_f64()))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Drop for Timeline {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Writes cloud-init and provisioning lines (and warnings) to `path`.
pub fn record_logs(runtime: &InstanceRuntime, path: &Path) -> tokio::task::JoinHandle<()> {
    let mut events = runtime.events();
    let path = path.to_owned();
    tokio::spawn(async move {
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        else {
            return;
        };
        loop {
            match events.recv().await {
                Ok(InstanceEvent::Log { source, line }) => {
                    let _ = writeln!(file, "[{source:?}] {line}");
                }
                Ok(InstanceEvent::Warning(message)) => {
                    let _ = writeln!(file, "[warning] {message}");
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(count)) => {
                    let _ = writeln!(file, "[lagged {count}]");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    })
}
