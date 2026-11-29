//! Bringing one account's Linux in line with the plugins it should have, off the monitoring
//! loop and one account at a time: plugins no longer wanted are removed (unless the list may
//! not remove any), then missing or changed ones are installed in the list's order. What is
//! going on is told to the loop as the rows the app shows, and the loop decides what comes next.

use std::collections::HashSet;

use bytes::Bytes;
use cm_instance::{InstallOutcome, InstalledPlugin, PluginPackage, PluginState, RemoveOutcome};
use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, ReceiverPluginState, ReceiverPluginStatus};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::cache::{Cache, Download, FetchError};
use super::detail;
use super::document::Plugin;
use crate::runtime::Account;

/// Plugins Linux reports beyond this many are left for a later adjustment.
const MAX_INSTALLED: usize = 64;

/// What the worker needs of an account's Linux.
pub(crate) trait Host: Send + Sync + 'static {
    fn installed(&self) -> impl Future<Output = Result<Vec<InstalledPlugin>, ApiError>> + Send;
    fn install(
        &self,
        package: &PluginPackage,
    ) -> impl Future<Output = Result<InstallOutcome, ApiError>> + Send;
    fn remove(&self, id: Uuid) -> impl Future<Output = Result<RemoveOutcome, ApiError>> + Send;
}

impl Host for Account {
    async fn installed(&self) -> Result<Vec<InstalledPlugin>, ApiError> {
        self.receiver_plugins().await
    }

    async fn install(&self, package: &PluginPackage) -> Result<InstallOutcome, ApiError> {
        self.install_receiver_plugin(package).await
    }

    async fn remove(&self, id: Uuid) -> Result<RemoveOutcome, ApiError> {
        self.remove_receiver_plugin(id).await
    }
}

pub(crate) enum Work<H> {
    Adjust(Job<H>),
    /// Deletes kept packages other than these (by SHA-256).
    Prune(HashSet<String>),
}

/// One adjustment of one account.
pub(crate) struct Job<H> {
    pub(crate) instance: InstanceId,
    pub(crate) generation: u64,
    pub(crate) host: H,
    /// In order; empty to remove everything.
    pub(crate) desired: Vec<Plugin>,
    /// Whether plugins Linux holds that `desired` doesn't name are removed, or left as they are.
    pub(crate) may_remove: bool,
    /// Cancelled when the account's plugins are no longer these; no further step starts.
    pub(crate) stop: CancellationToken,
}

pub(crate) struct News {
    pub(crate) instance: InstanceId,
    pub(crate) generation: u64,
    pub(crate) kind: NewsKind,
}

pub(crate) enum NewsKind {
    Rows(Vec<ReceiverPluginStatus>),
    /// The job is over. `may_hold`: whether Linux may still hold plugins; `None` when it was
    /// never read.
    Finished {
        may_hold: Option<bool>,
    },
}

/// Runs work in the order it comes until the loop goes away.
pub(crate) async fn run<H: Host, D: Download>(
    mut work: mpsc::UnboundedReceiver<Work<H>>,
    cache: Cache<D>,
    news: mpsc::UnboundedSender<News>,
) {
    while let Some(next) = work.recv().await {
        match next {
            Work::Prune(keep) => cache.prune(keep).await,
            Work::Adjust(job) => {
                let tell = |kind| {
                    let _ = news.send(News {
                        instance: job.instance,
                        generation: job.generation,
                        kind,
                    });
                };
                let may_hold = adjust(&job, &cache, &tell).await;
                tell(NewsKind::Finished { may_hold });
            }
        }
    }
}

/// A plugin as shown, and what is left to do about it.
struct Row {
    id: Uuid,
    name: String,
    state: ReceiverPluginState,
    detail: Option<String>,
    step: Step,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    None,
    Install(usize),
    Remove,
}

/// Why a job stopped before its last step.
enum Halt {
    /// Linux stopped or the job was called off; nothing more to show.
    Quiet,
    /// Linux could not be reached; what was left is shown as failed with this.
    Failed(String),
}

async fn adjust<H: Host, D: Download>(
    job: &Job<H>,
    cache: &Cache<D>,
    tell: &impl Fn(NewsKind),
) -> Option<bool> {
    if job.stop.is_cancelled() {
        return None;
    }
    let mut installed = match job.host.installed().await {
        Ok(installed) => installed,
        Err(error) => {
            if !is_gone(&error) {
                tracing::warn!(instance = %job.instance, code = %error.code, "could not read the receiver plugins in Linux");
            }
            return None;
        }
    };
    installed.truncate(MAX_INSTALLED);
    let mut rows = plan(&job.desired, &installed, job.may_remove);
    let show = |rows: &[Row]| tell(NewsKind::Rows(shown(rows)));
    show(&rows);
    let mut is_clean = true;
    let halt = run_steps(job, cache, &mut rows, &show, &mut is_clean).await;
    if let Some(Halt::Failed(detail)) = &halt {
        for row in rows.iter_mut().filter(|row| row.step != Step::None) {
            row.state = ReceiverPluginState::Failed;
            row.detail = Some(detail.clone());
            row.step = Step::None;
        }
        show(&rows);
    }
    match halt {
        Some(Halt::Quiet) => None,
        _ => Some(!(job.desired.is_empty() && rows.is_empty() && is_clean)),
    }
}

async fn run_steps<H: Host, D: Download>(
    job: &Job<H>,
    cache: &Cache<D>,
    rows: &mut Vec<Row>,
    show: &impl Fn(&[Row]),
    is_clean: &mut bool,
) -> Option<Halt> {
    while let Some(index) = rows.iter().position(|row| row.step == Step::Remove) {
        if job.stop.is_cancelled() {
            return Some(Halt::Quiet);
        }
        let (id, name) = (rows[index].id, rows[index].name.clone());
        match job.host.remove(id).await {
            Ok(outcome) => {
                if let RemoveOutcome::UninstallFailed { exit_code, output } = outcome {
                    let detail = detail::script("uninstall.sh", exit_code, &output);
                    tracing::warn!(instance = %job.instance, plugin = %name, %detail, "a receiver plugin's uninstall script failed; it was removed anyway");
                }
                rows.remove(index);
            }
            Err(error) if is_refused(&error) => {
                *is_clean = false;
                tracing::warn!(instance = %job.instance, plugin = %name, "Linux refused to remove a receiver plugin");
                let row = &mut rows[index];
                (row.state, row.step) = (ReceiverPluginState::Failed, Step::None);
                row.detail = Some(detail::short(&error.message));
            }
            Err(error) => {
                *is_clean = false;
                return Some(halt(job, &error));
            }
        }
        show(rows);
    }
    while let Some((index, at)) = rows
        .iter()
        .enumerate()
        .find_map(|(index, row)| match row.step {
            Step::Install(at) => Some((index, at)),
            Step::None | Step::Remove => None,
        })
    {
        if job.stop.is_cancelled() {
            return Some(Halt::Quiet);
        }
        let plugin = &job.desired[at];
        let (state, detail) = match install(job, cache, plugin).await {
            Ok(()) => (ReceiverPluginState::Installed, None),
            Err(Attempt::Failed(detail)) => {
                tracing::warn!(instance = %job.instance, plugin = %plugin.name, %detail, "a receiver plugin did not install");
                (ReceiverPluginState::Failed, Some(detail))
            }
            Err(Attempt::Halted(error)) => return Some(halt(job, &error)),
        };
        let row = &mut rows[index];
        (row.state, row.detail, row.step) = (state, detail, Step::None);
        show(rows);
    }
    None
}

enum Attempt {
    /// This plugin failed; the next ones are tried.
    Failed(String),
    /// Linux did not answer; nothing more is tried.
    Halted(ApiError),
}

async fn install<H: Host, D: Download>(
    job: &Job<H>,
    cache: &Cache<D>,
    plugin: &Plugin,
) -> Result<(), Attempt> {
    let zip: Bytes = cache.package(plugin).await.map_err(|error| {
        if let FetchError::Download(download) = &error {
            tracing::debug!(code = %download.code, "a receiver plugin package could not be downloaded");
        }
        Attempt::Failed(detail::short(&error.to_string()))
    })?;
    if job.stop.is_cancelled() {
        return Err(Attempt::Halted(ApiError::new(
            ErrorCode::Cancelled,
            "the plugins changed",
        )));
    }
    let package = PluginPackage {
        id: plugin.id,
        name: plugin.name.clone(),
        sha256: plugin.sha256.clone(),
        zip,
    };
    match job.host.install(&package).await {
        Ok(InstallOutcome::Installed) => Ok(()),
        Ok(InstallOutcome::Failed { exit_code, output }) => Err(Attempt::Failed(detail::script(
            "install.sh",
            exit_code,
            &output,
        ))),
        Err(error) if is_refused(&error) => Err(Attempt::Failed(detail::short(&error.message))),
        Err(error) => Err(Attempt::Halted(error)),
    }
}

fn halt<H>(job: &Job<H>, error: &ApiError) -> Halt {
    if is_gone(error) || job.stop.is_cancelled() {
        return Halt::Quiet;
    }
    tracing::warn!(instance = %job.instance, code = %error.code, "could not change the receiver plugins in Linux");
    Halt::Failed(detail::short(&format!(
        "The sandbox did not answer: {}",
        error.message
    )))
}

/// What to show and do: each wanted plugin in order (installed already, or to install),
/// then each one Linux holds that is no longer wanted (to remove, or kept as it is).
fn plan(desired: &[Plugin], installed: &[InstalledPlugin], may_remove: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = desired
        .iter()
        .enumerate()
        .map(|(at, plugin)| {
            let is_done = installed.iter().any(|present| {
                present.id == plugin.id
                    && present.sha256.eq_ignore_ascii_case(&plugin.sha256)
                    && present.state == PluginState::Installed
            });
            let (state, step) = if is_done {
                (ReceiverPluginState::Installed, Step::None)
            } else {
                (ReceiverPluginState::Installing, Step::Install(at))
            };
            Row {
                id: plugin.id,
                name: plugin.name.clone(),
                state,
                detail: None,
                step,
            }
        })
        .collect();
    let wanted: HashSet<Uuid> = desired.iter().map(|plugin| plugin.id).collect();
    let mut unwanted: HashSet<Uuid> = HashSet::new();
    for present in installed {
        if wanted.contains(&present.id) || !unwanted.insert(present.id) {
            continue;
        }
        let (state, detail, step) = match (may_remove, present.state) {
            (true, _) => (ReceiverPluginState::Removing, None, Step::Remove),
            (false, PluginState::Installed) => (ReceiverPluginState::Installed, None, Step::None),
            (false, PluginState::Failed) => (
                ReceiverPluginState::Failed,
                Some(detail::script(
                    "install.sh",
                    present.exit_code,
                    &present.output,
                )),
                Step::None,
            ),
        };
        rows.push(Row {
            id: present.id,
            name: present.name.clone(),
            state,
            detail,
            step,
        });
    }
    rows
}

fn shown(rows: &[Row]) -> Vec<ReceiverPluginStatus> {
    rows.iter()
        .map(|row| ReceiverPluginStatus {
            name: row.name.clone(),
            state: row.state,
            detail: row.detail.clone(),
        })
        .collect()
}

/// This package or operation alone was refused, here or by Linux.
fn is_refused(error: &ApiError) -> bool {
    error.code == ErrorCode::InvalidRequest
}

fn is_gone(error: &ApiError) -> bool {
    error.code == ErrorCode::InstanceNotRunning
}

#[cfg(test)]
mod tests;
