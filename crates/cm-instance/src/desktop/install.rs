//! Running an install or update script: progress measured at the gateway, as for Claude Code
//! and the packages from Debian (`progress`), and a download that stalls is ended and tried
//! again; apt picks up the partial files it kept. Each attempt runs in a scope of its own
//! (`scope`), stopped whole before the next one, so nothing of it holds apt's locks.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{GuestError, Output, OutputStream, RunOpts};
use parking_lot::Mutex;
use tokio::time::{Instant, MissedTickBehavior};

use super::script::{self, EXIT_DAMAGED, EXIT_SIGNING_KEY, EXIT_UNSUPPORTED, Line, Phase};
use super::{DesktopError, DesktopProgress, scope};
use crate::error::{InstanceError, Result, excerpt};
use crate::install::{INSTALL_DEADLINE, pause_after};
use crate::packages::scripts::EXIT_LOCKED;
use crate::progress::{LinkMeter, STALL_MIN_BYTES, STALL_WINDOW, Samples};
use crate::runtime::{Inner, VM_LINK};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
/// apt resumes what an ended attempt downloaded, so a few attempts usually get there.
const MAX_ATTEMPTS: u32 = 4;
/// An update that cannot finish in this long waits for the next day.
const UPDATE_DEADLINE: Duration = Duration::from_secs(30 * 60);
const TAIL_LINES: usize = 3;
const MAX_LOGGED_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Job {
    /// `announce`: show progress from the start, as something will be downloaded.
    Install { announce: bool },
    /// Shows progress only once there is something to download.
    Update,
}

impl Job {
    fn action(self) -> &'static str {
        match self {
            Self::Install { .. } => "installing Claude Desktop",
            Self::Update => "updating Claude Desktop",
        }
    }
}

enum Ended {
    Done,
    /// Worth another attempt: the download stalled or failed.
    Retryable(String),
    Refused(DesktopError),
    /// Linux went away or could not be asked.
    Lost(InstanceError),
}

/// Runs `script` as root with `input` on its stdin until it succeeds or there is no point.
pub(super) async fn run(inner: &Arc<Inner>, script: &str, input: Bytes, job: Job) -> Result<()> {
    let (deadline, attempts) = match job {
        Job::Install { .. } => (Instant::now() + INSTALL_DEADLINE, MAX_ATTEMPTS),
        Job::Update => (Instant::now() + UPDATE_DEADLINE, 1),
    };
    // What an earlier daemon's attempt left running would hold apt's locks.
    let mut is_clear = scope::stop(inner).await?;
    let mut attempt = 1;
    loop {
        let why = if is_clear {
            match attempt_once(inner, script, &input, job, deadline).await {
                Ended::Done => return Ok(()),
                Ended::Refused(error) => return Err(error.into()),
                Ended::Lost(error) => return Err(error),
                Ended::Retryable(why) => why,
            }
        } else {
            "an earlier attempt would not stop".to_owned()
        };
        // An attempt that was ended goes whole, before the pause, so it downloads no more.
        is_clear = scope::stop(inner).await?;
        let pause = pause_after(attempt);
        if attempt >= attempts || Instant::now() + pause >= deadline {
            return Err(
                DesktopError::Download(format!("{why} (attempt {attempt} of {attempts})")).into(),
            );
        }
        inner.warn(format!(
            "{}: {why}; trying again in {} s",
            job.action(),
            pause.as_secs()
        ));
        tokio::time::sleep(pause).await;
        attempt += 1;
    }
}

async fn attempt_once(
    inner: &Arc<Inner>,
    script: &str,
    input: &Bytes,
    job: Job,
    deadline: Instant,
) -> Ended {
    let client = match inner.ready_machine() {
        Ok(machine) => match machine.connected_client().await {
            Ok(client) => client,
            Err(error) => return Ended::Lost(error),
        },
        Err(error) => return Ended::Lost(error),
    };
    let seen = Arc::new(Mutex::new(Seen::default()));
    let options = RunOpts {
        sudo: true,
        timeout: deadline.saturating_duration_since(Instant::now()),
        max_output: 64 * 1024,
        on_line: Some(follow(inner, Arc::clone(&seen))),
    };
    // Dropping it before the script ends kills its `sudo`; `scope::stop` ends the rest.
    let scoped = scope::wrap(script);
    let run = client.run_with_input_ended_on_drop(&scoped, input.clone(), options);
    tokio::pin!(run);
    let publisher = Publisher { inner, job };
    if job == (Job::Install { announce: true }) {
        publisher.publish(DesktopProgress {
            received: 0,
            total: None,
        });
    }
    let now = Instant::now();
    let mut download: Option<Download> = None;
    let mut ticks = tokio::time::interval_at(now + SAMPLE_INTERVAL, SAMPLE_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            output = &mut run => return finished(output, &seen.lock(), job),
            _ = ticks.tick() => {
                let now = Instant::now();
                let (phase, size) = {
                    let seen = seen.lock();
                    (seen.phase, seen.size)
                };
                if phase == Phase::Network && download.is_none() {
                    download = Some(Download::start(inner, now));
                }
                let Some(download) = download.as_mut() else { continue };
                download.samples.record(now, download.meter.update(&inner.net.flows()));
                publisher.publish(download.progress(size));
                if phase == Phase::Network && download.samples.is_stalled(now) {
                    tracing::warn!(instance = %inner.spec.id, bytes = download.samples.bytes(), "the Claude Desktop download stalled");
                    return Ended::Retryable(format!(
                        "the download stalled: {:.1} KiB/s on average over the last {} minutes, below {} KiB/s",
                        download.samples.recent(now) as f64 / 1024.0 / STALL_WINDOW.as_secs_f64(),
                        STALL_WINDOW.as_secs() / 60,
                        STALL_MIN_BYTES / 1024 / STALL_WINDOW.as_secs(),
                    ));
                }
            }
        }
    }
}

/// What the script said so far.
#[derive(Debug)]
struct Seen {
    phase: Phase,
    size: Option<u64>,
    /// The last few lines on stderr, for errors.
    tail: VecDeque<String>,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            phase: Phase::Preparing,
            size: None,
            tail: VecDeque::with_capacity(TAIL_LINES),
        }
    }
}

fn follow(inner: &Inner, seen: Arc<Mutex<Seen>>) -> cm_guest::LineCallback {
    let instance = inner.spec.id;
    Box::new(move |stream, line| {
        let mut seen = seen.lock();
        match script::parse(line) {
            Line::Phase(phase) => {
                if seen.phase != phase {
                    tracing::info!(%instance, ?phase, "Claude Desktop setup");
                    seen.phase = phase;
                }
                return;
            }
            Line::Size(size) => {
                tracing::info!(%instance, size, "Claude Desktop download");
                seen.size = Some(size);
                return;
            }
            Line::Other => {}
        }
        if line.starts_with("dlstatus:") || line.trim().is_empty() {
            return;
        }
        let shown: String = line.chars().take(MAX_LOGGED_CHARS).collect();
        if stream == OutputStream::Stderr {
            if seen.tail.len() == TAIL_LINES {
                seen.tail.pop_front();
            }
            seen.tail.push_back(shown.clone());
        }
        tracing::debug!(%instance, stderr = stream == OutputStream::Stderr, line = %shown, "Claude Desktop setup");
    })
}

fn finished(output: std::result::Result<Output, GuestError>, seen: &Seen, job: Job) -> Ended {
    let output = match output {
        Ok(output) => output,
        Err(GuestError::Timeout { timeout, .. }) => {
            return Ended::Retryable(format!(
                "not done within {} minutes",
                timeout.as_secs() / 60
            ));
        }
        Err(error) => return Ended::Lost(error.into()),
    };
    if output.status.is_success() {
        return Ended::Done;
    }
    let tail: Vec<&str> = seen.tail.iter().map(String::as_str).collect();
    let why = format!("{:?}: {}", output.status, excerpt(&tail.join(" / ")));
    let code = match output.status {
        cm_guest::ExitStatus::Code(code) => Some(code),
        _ => None,
    };
    match code {
        Some(EXIT_SIGNING_KEY) => Ended::Refused(DesktopError::SigningKey),
        Some(EXIT_UNSUPPORTED) => Ended::Refused(DesktopError::Unsupported(excerpt(
            tail.last()
                .map_or("", |line| line.rsplit(' ').next().unwrap_or("")),
        ))),
        Some(EXIT_DAMAGED) => Ended::Refused(DesktopError::Failed(why)),
        // Another apt held dpkg's lock all the while the script waited; it may let go.
        Some(EXIT_LOCKED) => Ended::Retryable(format!("{}: {why}", job.action())),
        // The network failed us; apt keeps what it downloaded for the next attempt.
        _ if seen.phase == Phase::Network => Ended::Retryable(format!("{}: {why}", job.action())),
        _ => Ended::Refused(DesktopError::Failed(why)),
    }
}

/// The download so far: what the VM's connections received since the network phase began.
struct Download {
    meter: LinkMeter,
    samples: Samples,
    /// What had arrived when apt said how much the packages are.
    base: Option<u64>,
}

impl Download {
    fn start(inner: &Inner, now: Instant) -> Self {
        Self {
            meter: LinkMeter::start(VM_LINK, &inner.net.flows()),
            samples: Samples::new(now),
            base: None,
        }
    }

    /// Indexes and the key come before apt knows the packages' size, so the total is what had
    /// arrived by then plus that size.
    fn progress(&mut self, size: Option<u64>) -> DesktopProgress {
        let received = self.samples.bytes();
        let total = size
            .filter(|size| *size > 0)
            .map(|size| self.base.get_or_insert(received).saturating_add(size));
        DesktopProgress {
            received: total.map_or(received, |total| received.min(total)),
            total,
        }
    }
}

struct Publisher<'a> {
    inner: &'a Inner,
    job: Job,
}

impl Publisher<'_> {
    fn publish(&self, progress: DesktopProgress) {
        let is_shown = match self.job {
            Job::Install { announce } => announce || progress.total.is_some(),
            Job::Update => progress.total.is_some(),
        };
        if !is_shown {
            return;
        }
        self.inner.desktop.progress.send_if_modified(|current| {
            let is_changed = *current != Some(progress);
            *current = Some(progress);
            is_changed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(phase: Phase, stderr: &[&str]) -> Seen {
        Seen {
            phase,
            size: None,
            tail: stderr.iter().map(|line| (*line).to_owned()).collect(),
        }
    }

    fn exited(code: u32) -> std::result::Result<Output, GuestError> {
        Ok(Output {
            status: cm_guest::ExitStatus::Code(code),
            stdout: Vec::new(),
            stderr: Vec::new(),
            truncated: false,
        })
    }

    #[test]
    fn our_refusals_are_final_and_network_failures_are_tried_again() {
        let job = Job::Install { announce: true };
        let key = finished(exited(EXIT_SIGNING_KEY), &seen(Phase::Network, &[]), job);
        assert!(matches!(key, Ended::Refused(DesktopError::SigningKey)));
        let other = finished(
            exited(EXIT_UNSUPPORTED),
            &seen(
                Phase::Preparing,
                &["Claude Desktop has no Linux build for armhf"],
            ),
            job,
        );
        assert!(
            matches!(other, Ended::Refused(DesktopError::Unsupported(arch)) if arch == "armhf")
        );
        let fetch = finished(
            exited(100),
            &seen(
                Phase::Network,
                &["E: Failed to fetch https://downloads.claude.ai/x.deb"],
            ),
            job,
        );
        assert!(matches!(fetch, Ended::Retryable(why) if why.contains("Failed to fetch")));
        let dpkg = finished(
            exited(100),
            &seen(
                Phase::Unpacking,
                &["E: Sub-process /usr/bin/dpkg returned an error code (1)"],
            ),
            job,
        );
        assert!(matches!(dpkg, Ended::Refused(DesktopError::Failed(why)) if why.contains("dpkg")));
        assert!(matches!(
            finished(exited(0), &seen(Phase::Files, &[]), job),
            Ended::Done
        ));
        let locked = finished(
            exited(EXIT_LOCKED),
            &seen(
                Phase::Preparing,
                &["another apt or dpkg still holds the dpkg lock"],
            ),
            job,
        );
        assert!(
            matches!(locked, Ended::Retryable(why) if why.contains("dpkg lock")),
            "a lock held while preparing is worth another attempt"
        );
        let lost = finished(Err(GuestError::Closed), &seen(Phase::Network, &[]), job);
        assert!(matches!(lost, Ended::Lost(_)));
    }

    #[test]
    fn progress_adds_the_packages_to_what_came_before_and_never_overshoots() {
        let start = Instant::now();
        let mut download = Download {
            meter: LinkMeter::start(VM_LINK, &[]),
            samples: Samples::new(start),
            base: None,
        };
        download.samples.record(start + SAMPLE_INTERVAL, 6_000_000);
        assert_eq!(
            download.progress(None),
            DesktopProgress {
                received: 6_000_000,
                total: None
            }
        );
        assert_eq!(
            download.progress(Some(0)).total,
            None,
            "nothing to download"
        );
        assert_eq!(
            download.progress(Some(184_000_000)).total,
            Some(190_000_000)
        );
        download
            .samples
            .record(start + 2 * SAMPLE_INTERVAL, 200_000_000);
        assert_eq!(
            download.progress(Some(184_000_000)),
            DesktopProgress {
                received: 190_000_000,
                total: Some(190_000_000)
            }
        );
    }
}
