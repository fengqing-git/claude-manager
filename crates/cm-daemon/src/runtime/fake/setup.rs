//! Claude Code's first-time setup, simulated: the steps a real account reports (packages
//! from the app's own copies, so without a download), with the installer's download progress
//! once a second, Google Chrome where it is the account's browser, then done for good.

use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{DesktopApp, SetupProgress, SetupState, SetupStep};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{FakeRuntime, lock};
use crate::runtime::{ReportFn, RuntimeUpdate};

/// About what Claude Code's installer downloads: the compressed binary, by its manifest.
const INSTALLER_BYTES: u64 = 102_117_787;
/// How often the installer's progress is reported, as for a real account.
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

pub(super) struct Simulation {
    pub(super) runtime: Arc<FakeRuntime>,
    pub(super) id: InstanceId,
    /// Linux gets Google Chrome, the account's browser.
    pub(super) installs_chrome: bool,
    pub(super) report: Arc<ReportFn>,
    pub(super) setup: watch::Sender<Option<SetupState>>,
    /// Before the first step.
    pub(super) pause: Duration,
    /// How long each step takes.
    pub(super) step: Duration,
}

impl Simulation {
    fn set(&self, state: SetupState) {
        (self.report)(RuntimeUpdate::Setup(state.clone()));
        self.setup.send_replace(Some(state));
    }
}

/// Runs the setup until it is done or `ended` (the account stopped) is cancelled.
pub(super) async fn run(simulation: Simulation, ended: CancellationToken) {
    tokio::select! {
        () = simulate(&simulation) => {}
        () = ended.cancelled() => {}
    }
}

async fn simulate(simulation: &Simulation) {
    tokio::time::sleep(simulation.pause).await;
    for step in [SetupStep::System, SetupStep::Packages] {
        simulation.set(SetupState::Running {
            step,
            progress: None,
        });
        tokio::time::sleep(simulation.step).await;
    }
    let started = Instant::now();
    let seconds = simulation.step.as_secs_f64().max(0.001);
    loop {
        let elapsed = started.elapsed();
        if elapsed >= simulation.step {
            break;
        }
        let share = elapsed.as_secs_f64() / seconds;
        let is_first = elapsed.is_zero();
        simulation.set(SetupState::Running {
            step: SetupStep::ClaudeCode,
            progress: Some(SetupProgress {
                attempt: 1,
                bytes: whole(INSTALLER_BYTES as f64 * share),
                bytes_per_second: if is_first {
                    0
                } else {
                    whole(INSTALLER_BYTES as f64 / seconds)
                },
                retry_in_seconds: None,
                done: Some(whole(INSTALLER_BYTES as f64 * share)),
                total: Some(whole(INSTALLER_BYTES as f64)),
            }),
        });
        tokio::time::sleep(PROGRESS_INTERVAL.min(simulation.step - elapsed)).await;
    }
    // As for a real account, a failure here does not hold anything else back.
    if simulation.installs_chrome {
        simulation.set(SetupState::Running {
            step: SetupStep::Browser,
            progress: None,
        });
        tokio::time::sleep(simulation.step).await;
        if !lock(&simulation.runtime.no_chrome).contains(&simulation.id) {
            lock(&simulation.runtime.desktops).insert((simulation.id, DesktopApp::Chrome));
        }
    }
    lock(&simulation.runtime.provisioned).insert(simulation.id);
    simulation.set(SetupState::Done);
}

fn whole(value: f64) -> u32 {
    // Saturates; the simulated sizes stay far below.
    value as u32
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::children::ChildRegistry;

    fn simulation(step: Duration) -> (Simulation, Arc<Mutex<Vec<SetupState>>>) {
        let reports = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&reports);
        let report: ReportFn = Box::new(move |update| {
            if let RuntimeUpdate::Setup(state) = update {
                seen.lock().unwrap().push(state);
            }
        });
        let runtime = Arc::new(FakeRuntime::new(
            Duration::from_millis(100),
            ChildRegistry::new(std::env::temp_dir().join("cm-fake-setup-unused")),
        ));
        let simulation = Simulation {
            runtime,
            id: InstanceId::generate(),
            installs_chrome: false,
            report: Arc::new(report),
            setup: watch::Sender::new(Some(SetupState::Pending)),
            pause: Duration::from_millis(100),
            step,
        };
        (simulation, reports)
    }

    #[tokio::test(start_paused = true)]
    async fn steps_follow_the_real_order_with_download_progress() {
        let (simulation, reports) = simulation(Duration::from_secs(3));
        let started = Instant::now();
        simulate(&simulation).await;
        assert_eq!(started.elapsed(), Duration::from_millis(9_100));
        let reports = reports.lock().unwrap().clone();
        let steps: Vec<SetupState> = reports
            .iter()
            .map(|state| match state {
                SetupState::Running { step, .. } => SetupState::Running {
                    step: *step,
                    progress: None,
                },
                other => other.clone(),
            })
            .collect();
        let running = |step| SetupState::Running {
            step,
            progress: None,
        };
        assert_eq!(
            steps,
            [
                running(SetupStep::System),
                running(SetupStep::Packages),
                running(SetupStep::ClaudeCode),
                running(SetupStep::ClaudeCode),
                running(SetupStep::ClaudeCode),
                SetupState::Done,
            ]
        );
        let downloaded: Vec<_> = reports
            .iter()
            .filter_map(|state| match state {
                SetupState::Running {
                    progress: Some(progress),
                    ..
                } => Some((
                    progress.bytes,
                    progress.bytes_per_second,
                    progress.done,
                    progress.total,
                )),
                _ => None,
            })
            .collect();
        // A third of the compressed binary a second, with its size known.
        let total = Some(102_117_787);
        assert_eq!(
            downloaded,
            [
                (0, 0, Some(0), total),
                (34_039_262, 34_039_262, Some(34_039_262), total),
                (68_078_524, 34_039_262, Some(68_078_524), total)
            ]
        );
        assert_eq!(*simulation.setup.borrow(), Some(SetupState::Done));
        assert!(lock(&simulation.runtime.provisioned).contains(&simulation.id));
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_ends_the_setup_unfinished() {
        let (simulation, reports) = simulation(Duration::from_secs(3));
        let ended = CancellationToken::new();
        let stop = ended.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            stop.cancel();
        });
        let runtime = Arc::clone(&simulation.runtime);
        let id = simulation.id;
        run(simulation, ended).await;
        assert!(!lock(&runtime.provisioned).contains(&id));
        assert!(!reports.lock().unwrap().contains(&SetupState::Done));
    }
}
