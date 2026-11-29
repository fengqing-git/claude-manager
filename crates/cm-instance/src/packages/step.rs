//! The `Packages` step: git and ncurses-term from the packages that ship with the app, and
//! only when those cannot be used, from Debian through the proxy as before.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{GuestClient, OutputStream, RunOpts};
use parking_lot::Mutex;
use tokio::time::{Instant, MissedTickBehavior};

use super::OfflinePackages;
use super::scripts::{self, AptLine};
use crate::error::{InstanceError, Result, chain, excerpt};
use crate::install::{FileProgress, Report};
use crate::machine::Machine;
use crate::progress::{LinkMeter, Samples};
use crate::runtime::{Inner, VM_LINK};
use crate::state::{InstanceEvent, LogSource};

pub(crate) const REQUESTED: [&str; 2] = ["git", "ncurses-term"];
/// Waiting for apt-daily and the dpkg lock alone can take 10 minutes each.
const PACKAGES_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const QUICK_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_LINE_CHARS: usize = 2000;
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const ACTION: &str = "installing packages";

/// Where the packages came from, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    AlreadyInstalled,
    Bundled,
    Network,
}

pub(crate) async fn install(inner: &Arc<Inner>, machine: &Machine) -> Result<()> {
    let requested: Vec<String> = REQUESTED.iter().map(|name| (*name).to_owned()).collect();
    let client = machine.connected_client().await?;
    // Before anything could run `apt-get update`, so neither path fetches source indexes.
    match run_quick(&client, scripts::SOURCES_SCRIPT, true).await {
        Ok(output) => log_lines(inner, &output),
        Err(error) => inner.warn(format!(
            "cannot leave apt with binary indexes only: {}",
            chain(&error)
        )),
    }
    let missing = run_quick(&client, &scripts::missing_script(&requested), false).await?;
    if missing.trim().is_empty() {
        record(inner, Source::AlreadyInstalled);
        return Ok(());
    }
    match &inner.packages {
        Some(packages) => match install_bundled(inner, &client, packages).await {
            Ok(()) => {
                record(inner, Source::Bundled);
                return Ok(());
            }
            Err(error) => inner.warn(format!(
                "the packages that ship with Claude Manager could not be installed, downloading them from Debian instead: {}",
                chain(&error)
            )),
        },
        None => tracing::info!(
            instance = %inner.spec.id,
            "no Debian packages ship with this build; downloading them from Debian"
        ),
    }
    install_from_network(inner, &client, &requested).await?;
    record(inner, Source::Network);
    Ok(())
}

fn record(inner: &Inner, source: Source) {
    let source_name = match source {
        Source::AlreadyInstalled => "already installed",
        Source::Bundled => "bundled with the app",
        Source::Network => "Debian through the proxy",
    };
    tracing::info!(instance = %inner.spec.id, source = source_name, "git and ncurses-term are installed");
    inner.emit(InstanceEvent::Log {
        source: LogSource::Provisioning,
        line: format!("packages: {source_name}"),
    });
}

async fn install_bundled(
    inner: &Arc<Inner>,
    client: &GuestClient,
    packages: &OfflinePackages,
) -> Result<()> {
    let reading = packages.clone();
    let archive = tokio::task::spawn_blocking(move || reading.archive())
        .await
        .map_err(InstanceError::join("reading the bundled packages"))??;
    let script = scripts::offline_script(packages.pins(), packages.requested());
    let output = client
        .run_with_input(&script, Bytes::from(archive), logged(inner, None))
        .await?;
    finished(output)
}

async fn install_from_network(
    inner: &Arc<Inner>,
    client: &GuestClient,
    requested: &[String],
) -> Result<()> {
    let apt = Arc::new(Mutex::new(AptProgress::default()));
    let options = logged(inner, Some(Arc::clone(&apt)));
    let report = Report::new(&inner.install_progress);
    let script = scripts::network_script(requested);
    let run = client.run(&script, options);
    tokio::pin!(run);
    let now = Instant::now();
    let mut meter = LinkMeter::start(VM_LINK, &inner.net.flows());
    let mut samples = Samples::new(now);
    let mut ticks = tokio::time::interval_at(now + SAMPLE_INTERVAL, SAMPLE_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let output = loop {
        tokio::select! {
            output = &mut run => break output?,
            _ = ticks.tick() => {
                let now = Instant::now();
                samples.record(now, meter.update(&inner.net.flows()));
                let file = apt.lock().file();
                report.running(1, samples.bytes(), samples.rate(now), file);
            }
        }
    };
    finished(output)
}

fn finished(output: cm_guest::Output) -> Result<()> {
    if output.status.is_success() {
        return Ok(());
    }
    let stderr = output.stderr_text();
    let last_lines: Vec<&str> = stderr.lines().rev().take(3).collect();
    let last_lines: Vec<&str> = last_lines.into_iter().rev().collect();
    Err(InstanceError::GuestCommand {
        action: ACTION,
        detail: format!("{:?}: {}", output.status, excerpt(&last_lines.join(" / "))),
    })
}

/// A root script whose output lines become log events; apt's progress lines feed `apt`.
fn logged(inner: &Inner, apt: Option<Arc<Mutex<AptProgress>>>) -> RunOpts {
    let events = inner.events.clone();
    RunOpts {
        sudo: true,
        timeout: PACKAGES_TIMEOUT,
        max_output: 64 * 1024,
        on_line: Some(Box::new(move |stream, line| {
            if let Some(apt) = &apt {
                match scripts::parse_line(line) {
                    AptLine::Size(total) => {
                        apt.lock().sized(total);
                        return;
                    }
                    AptLine::Percent(percent) => {
                        apt.lock().percent = Some(percent);
                        return;
                    }
                    AptLine::Other => {}
                }
            }
            let mut line: String = line.chars().take(MAX_LINE_CHARS).collect();
            if stream == OutputStream::Stderr {
                line.insert_str(0, "! ");
            }
            let _ = events.send(InstanceEvent::Log {
                source: LogSource::Provisioning,
                line,
            });
        })),
    }
}

async fn run_quick(client: &GuestClient, script: &str, sudo: bool) -> Result<String> {
    let output = client
        .run(
            script,
            RunOpts {
                sudo,
                timeout: QUICK_TIMEOUT,
                ..RunOpts::default()
            },
        )
        .await?;
    if !output.status.is_success() {
        return Err(InstanceError::GuestCommand {
            action: ACTION,
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        });
    }
    Ok(output.stdout_text())
}

fn log_lines(inner: &Inner, output: &str) {
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        tracing::info!(instance = %inner.spec.id, %line, "provisioning");
        inner.emit(InstanceEvent::Log {
            source: LogSource::Provisioning,
            line: line.chars().take(MAX_LINE_CHARS).collect(),
        });
    }
}

/// apt's own view of the install's download.
#[derive(Debug, Default)]
struct AptProgress {
    total: Option<u64>,
    percent: Option<f64>,
}

impl AptProgress {
    /// The size comes between `update` and `install`: earlier percentages were the update's.
    fn sized(&mut self, total: u64) {
        self.total = Some(total).filter(|total| *total > 0);
        self.percent = None;
    }

    fn file(&self) -> Option<FileProgress> {
        let total = self.total?;
        let percent = self.percent.unwrap_or(0.0).clamp(0.0, 100.0);
        Some(FileProgress {
            // Rounded down; at most `total`.
            done: ((total as f64) * percent / 100.0) as u64,
            total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apt_progress_counts_only_the_install_download() {
        let mut apt = AptProgress {
            percent: Some(80.0),
            ..AptProgress::default()
        };
        assert_eq!(apt.file(), None, "the update has no known size");
        apt.sized(20_000_000);
        assert_eq!(
            apt.file(),
            Some(FileProgress {
                done: 0,
                total: 20_000_000
            })
        );
        apt.percent = Some(25.0);
        assert_eq!(apt.file().unwrap().done, 5_000_000);
        apt.percent = Some(100.0);
        assert_eq!(apt.file().unwrap().done, 20_000_000);
        apt.sized(0);
        assert_eq!(apt.file(), None, "nothing to download");
    }
}
