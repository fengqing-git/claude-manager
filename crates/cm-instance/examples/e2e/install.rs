//! Claude Code's installation as the UI would follow it: download progress,
//! stalls and retries, recorded while provisioning runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_instance::{InstallProgress, InstanceEvent, InstanceRuntime};
use parking_lot::Mutex;
use tokio::sync::broadcast::error::RecvError;

/// Printed (stdout only) at most this often while the download runs.
const PRINT_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Seen {
    updates: usize,
    /// Per attempt: most bytes, fastest rate.
    attempts: Vec<(u32, u64, u64)>,
    retries: Vec<String>,
}

pub struct InstallWatch {
    seen: Arc<Mutex<Seen>>,
    tasks: [tokio::task::JoinHandle<()>; 2],
}

pub fn follow(runtime: &InstanceRuntime) -> InstallWatch {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut progress = runtime.install_progress();
    let sink = Arc::clone(&seen);
    let progress_task = tokio::spawn(async move {
        let started = Instant::now();
        let mut printed: Option<Instant> = None;
        loop {
            if let Some(current) = *progress.borrow_and_update() {
                record(&sink, current);
                if printed.is_none_or(|at| at.elapsed() >= PRINT_INTERVAL) {
                    println!(
                        "  {:>6.1}s {}",
                        started.elapsed().as_secs_f64(),
                        describe(&current)
                    );
                    printed = Some(Instant::now());
                }
            }
            if progress.changed().await.is_err() {
                return;
            }
        }
    });
    let mut events = runtime.events();
    let sink = Arc::clone(&seen);
    let events_task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(InstanceEvent::Warning(text)) if text.starts_with("installing Claude Code") => {
                    println!("  retry: {text}");
                    sink.lock().retries.push(text);
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    });
    InstallWatch {
        seen,
        tasks: [progress_task, events_task],
    }
}

fn record(seen: &Mutex<Seen>, progress: InstallProgress) {
    let mut seen = seen.lock();
    seen.updates += 1;
    match seen.attempts.last_mut() {
        Some((attempt, bytes, rate)) if *attempt == progress.attempt => {
            *bytes = (*bytes).max(progress.bytes);
            *rate = (*rate).max(progress.bytes_per_second);
        }
        _ => seen
            .attempts
            .push((progress.attempt, progress.bytes, progress.bytes_per_second)),
    }
}

/// What the UI would say, e.g. "downloading Claude Code: 42.0 MB, 1.2 MB/s (attempt 1)".
pub fn describe(progress: &InstallProgress) -> String {
    match progress.retry_in {
        Some(pause) => format!(
            "attempt {} ended; trying again in {} s",
            progress.attempt,
            pause.as_secs()
        ),
        None => format!(
            "downloading Claude Code: {:.1} MB, {:.1} MB/s (attempt {})",
            progress.bytes as f64 / 1e6,
            progress.bytes_per_second as f64 / 1e6,
            progress.attempt
        ),
    }
}

impl InstallWatch {
    pub fn updates(&self) -> usize {
        self.seen.lock().updates
    }

    pub fn retries(&self) -> Vec<String> {
        self.seen.lock().retries.clone()
    }

    pub fn summary(&self) -> String {
        let seen = self.seen.lock();
        let attempts: Vec<String> = seen
            .attempts
            .iter()
            .map(|(attempt, bytes, rate)| {
                format!(
                    "attempt {attempt}: {:.1} MB, peak {:.1} MB/s",
                    *bytes as f64 / 1e6,
                    *rate as f64 / 1e6
                )
            })
            .collect();
        format!(
            "{} progress updates; {}; retries: {:?}",
            seen.updates,
            attempts.join(" · "),
            seen.retries
        )
    }
}

impl Drop for InstallWatch {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}
