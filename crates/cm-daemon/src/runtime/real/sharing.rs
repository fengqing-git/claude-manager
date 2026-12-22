//! Handing an account's shared folders and conversation sharing to its runtime. One task per
//! account applies the newest settings in order, so a slow change never overtakes a newer
//! one, and callers can wait until theirs is in place. Copying shared-project conversations
//! can take long, so a change only takes away what the account no longer sees before it
//! applies; the copying happens every two seconds after that and yields to newer changes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_instance::{
    DataPaths, FolderIdentity, HostSessionSync, InstanceError, Project, SessionSharing,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::RealAccount;
use crate::errors::Chain;

/// What an account should see: canonical folders that never overlap, and where
/// `~/.claude/projects` points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharingTarget {
    pub(crate) folders: Vec<TargetFolder>,
    pub(crate) sharing: SessionSharing,
    /// The folders that hold accounts' disks, kept out of `folders` and hidden inside them.
    pub(crate) disk_roots: Vec<PathBuf>,
}

/// One shared folder as an account sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetFolder {
    pub(crate) path: PathBuf,
    /// What the folder was when it was shared.
    pub(crate) identity: FolderIdentity,
    /// The folder is read-only for this account.
    pub(crate) read_only: bool,
}

type Desired = (u64, Option<SharingTarget>);

pub(crate) struct SharingHandle {
    desired: watch::Sender<Desired>,
    applied: watch::Receiver<u64>,
}

impl SharingHandle {
    pub(super) fn spawn(account: Weak<RealAccount>, closing: CancellationToken) -> Self {
        let (desired, wanted) = watch::channel((0, None));
        let (done, applied) = watch::channel(0);
        tokio::spawn(work(account, wanted, done, closing));
        Self { desired, applied }
    }

    /// Asks for `target`; returns the generation to wait for. Repeating the current target
    /// changes nothing.
    pub(crate) fn set(&self, target: SharingTarget) -> u64 {
        let mut generation = 0;
        self.desired.send_if_modified(|(current, wanted)| {
            let is_new = wanted.as_ref() != Some(&target);
            if is_new {
                *current += 1;
                *wanted = Some(target);
            }
            generation = *current;
            is_new
        });
        generation
    }

    /// The target asked for last, applied or not; `None` before the first.
    pub(crate) fn wanted(&self) -> Option<SharingTarget> {
        self.desired.borrow().1.clone()
    }

    /// Waits until `generation` (or a newer one) was applied, up to `limit`.
    pub(crate) async fn applied(&self, generation: u64, limit: Duration) -> bool {
        let mut applied = self.applied.clone();
        let reached = tokio::time::timeout(limit, applied.wait_for(|done| *done >= generation));
        matches!(reached.await, Ok(Ok(_)))
    }
}

async fn work(
    account: Weak<RealAccount>,
    mut wanted: watch::Receiver<Desired>,
    done: watch::Sender<u64>,
    closing: CancellationToken,
) {
    let mut current: Option<SharingTarget> = None;
    let mut sessions = HostSessionSync::default();
    let mut reported_rejections = None;
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            () = closing.cancelled() => {
                if let (Some(account), Some(target)) = (account.upgrade(), current.as_ref()) {
                    let pass = Pass::Full(Arc::new(AtomicBool::new(false)));
                    sync_sessions(&account, &mut sessions, &mut reported_rejections, target, pass).await;
                }
                return;
            },
            _ = tick.tick(), if current.as_ref().is_some_and(|target| matches!(target.sharing, SessionSharing::HostProjects(_))) => {
                if let (Some(account), Some(target)) = (account.upgrade(), current.as_ref()) {
                    let still_wanted = wanted.borrow().1.as_ref() == Some(target);
                    if !still_wanted
                        || !sync_native_sessions(&account, target, wanted.clone(), &closing).await
                    {
                        continue;
                    }
                    let synced = {
                        let stop = Arc::new(AtomicBool::new(false));
                        let mut changes = wanted.clone();
                        let pass = sync_sessions(&account, &mut sessions, &mut reported_rejections, target, Pass::Full(Arc::clone(&stop)));
                        tokio::pin!(pass);
                        tokio::select! {
                            synced = &mut pass => synced,
                            _ = changes.changed() => {
                                stop.store(true, Ordering::Relaxed);
                                pass.await
                            }
                        }
                    };
                    if synced == Synced::Interrupted || wanted.borrow().1.as_ref() != Some(target) {
                        continue;
                    }
                    let sharing = if synced == Synced::Yes { target.sharing } else { SessionSharing::Off };
                    let _ = account.runtime.set_session_sharing(sharing).await;
                }
                continue;
            },
            changed = wanted.changed() => if changed.is_err() { return },
        }
        let (generation, target) = wanted.borrow_and_update().clone();
        let Some(target) = target else {
            continue;
        };
        let Some(account) = account.upgrade() else {
            return;
        };
        let sessions_ready = sync_sessions(
            &account,
            &mut sessions,
            &mut reported_rejections,
            &target,
            Pass::Revoke,
        )
        .await
            == Synced::Yes;
        if wanted.borrow().0 != generation {
            continue;
        }
        if current
            .as_ref()
            .is_some_and(|target| matches!(target.sharing, SessionSharing::HostProjects(_)))
            && !matches!(target.sharing, SessionSharing::HostProjects(_))
        {
            let paths = session_paths(&account);
            let id = account.id.as_uuid();
            let mut owned = std::mem::take(&mut sessions);
            match tokio::task::spawn_blocking(move || {
                let result = owned.withdraw(&paths, id);
                (owned, result)
            })
            .await
            {
                Ok((state, result)) => {
                    sessions = state;
                    if let Err(error) = result {
                        tracing::warn!(instance = %account.id, error = %error, "could not archive withdrawn project conversations");
                    }
                }
                Err(error) => {
                    tracing::warn!(instance = %account.id, error = %error, "project conversation withdrawal failed")
                }
            }
        }
        let mut applied_target = target.clone();
        if !sessions_ready && matches!(target.sharing, SessionSharing::HostProjects(_)) {
            applied_target.sharing = SessionSharing::Off;
        }
        if wanted.borrow().0 != generation {
            continue;
        }
        apply(&account, current.as_ref(), &applied_target).await;
        drop(account);
        current = Some(target);
        done.send_replace(generation);
    }
}

async fn apply(account: &RealAccount, current: Option<&SharingTarget>, target: &SharingTarget) {
    // First, so that no folder reaches Linux with a disk in it that Linux may see.
    if current.map(|current| &current.disk_roots) != Some(&target.disk_roots) {
        let roots = target.disk_roots.clone();
        if let Err(error) = account.runtime.set_disk_roots(roots).await {
            tracing::warn!(instance = %account.id, error = %Chain(&error), "shared folders are not fully applied");
        }
    }
    if current.map(|current| &current.folders) != Some(&target.folders) {
        let mut projects: Vec<Project> = target
            .folders
            .iter()
            .map(|folder| Project {
                path: folder.path.clone(),
                read_only: folder.read_only,
                identity: folder.identity,
            })
            .collect();
        // One unusable folder must not keep the others (or a removal) from applying.
        loop {
            match account.runtime.set_projects(projects.clone()).await {
                Ok(()) => break,
                Err(InstanceError::InvalidProject { path, reason }) => {
                    tracing::warn!(
                        instance = %account.id,
                        path = %path.display(),
                        reason = %reason,
                        "a shared folder cannot be shared now"
                    );
                    projects.retain(|project| project.path != path);
                }
                Err(error) => {
                    tracing::warn!(instance = %account.id, error = %Chain(&error), "shared folders are not fully applied");
                    break;
                }
            }
        }
    }
    if (current.map(|current| current.sharing) != Some(target.sharing)
        || matches!(target.sharing, SessionSharing::HostProjects(_)))
        && let Err(error) = account.runtime.set_session_sharing(target.sharing).await
    {
        tracing::warn!(instance = %account.id, error = %Chain(&error), "conversation sharing is not fully applied");
    }
}

fn session_paths(account: &RealAccount) -> DataPaths {
    DataPaths {
        instances: account.services.paths.instances_dir(),
        conversations: account.services.paths.conversations_dir(),
        mac_conversations: account.services.home.join(".claude").join("projects"),
    }
}

/// How far to bring an account's shared-project conversations up to date.
enum Pass {
    /// Only take away what the account no longer sees; quick, so a change applies at once.
    Revoke,
    /// Copy both ways; gives up soon after the flag is set.
    Full(Arc<AtomicBool>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Synced {
    Yes,
    No,
    /// Stopped for a newer change; nothing to conclude.
    Interrupted,
}

async fn sync_sessions(
    account: &RealAccount,
    state: &mut HostSessionSync,
    reported_rejections: &mut Option<String>,
    target: &SharingTarget,
    pass: Pass,
) -> Synced {
    if !matches!(target.sharing, SessionSharing::HostProjects(_)) {
        return Synced::Yes;
    }
    let paths = session_paths(account);
    let id = account.id.as_uuid();
    let projects: Vec<Project> = target
        .folders
        .iter()
        .map(|folder| Project {
            path: folder.path.clone(),
            identity: folder.identity,
            read_only: folder.read_only,
        })
        .collect();
    let mut owned = std::mem::take(state);
    match tokio::task::spawn_blocking(move || {
        let result = match pass {
            Pass::Revoke => owned.prepare(&paths, id, &projects),
            Pass::Full(stop) => owned.sync_until(&paths, id, &projects, &stop),
        };
        (owned, result)
    })
    .await
    {
        Ok((updated, result)) => {
            *state = updated;
            match result {
                Ok(report) => {
                    let reasons = serde_json::to_string(&report.reasons).ok();
                    let rejection_changed = report.rejected > 0 && *reported_rejections != reasons;
                    *reported_rejections = reasons;
                    if report.imported
                        + report.exported
                        + report.conflicts
                        + report.titles_imported
                        + report.titles_exported
                        > 0
                        || rejection_changed
                    {
                        tracing::info!(instance = %account.id, imported = report.imported, exported = report.exported,
                            titles_imported = report.titles_imported, titles_exported = report.titles_exported,
                            conflicts = report.conflicts, rejected = report.rejected, reasons = ?report.reasons,
                            "shared-project conversations synchronized");
                    }
                    Synced::Yes
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                    Synced::Interrupted
                }
                Err(error) => {
                    tracing::warn!(instance = %account.id, error = %error, "shared-project conversations could not be synchronized");
                    Synced::No
                }
            }
        }
        Err(error) => {
            tracing::warn!(instance = %account.id, error = %error, "shared-project conversation worker failed");
            Synced::No
        }
    }
}

async fn sync_native_sessions(
    account: &RealAccount,
    target: &SharingTarget,
    mut wanted: watch::Receiver<Desired>,
    closing: &CancellationToken,
) -> bool {
    if !account.runtime.state().borrow().is_ready() {
        return true;
    }
    let roots: Vec<String> = target
        .folders
        .iter()
        .filter_map(|folder| cm_instance::guest_path(&folder.path))
        .collect();
    let Ok(roots) = serde_json::to_string(&roots) else {
        return true;
    };
    let run = async {
        let mut session = account
            .runtime
            .open_service(vec![cm_instance::SESSION_SYNC.to_owned(), roots])
            .await?;
        while let Some(event) = session.recv().await {
            if let cm_instance::SessionEvent::Exit(status) = event {
                return Ok::<bool, InstanceError>(status.is_success());
            }
        }
        Ok(false)
    };
    tokio::select! {
        biased;
        () = closing.cancelled() => false,
        _ = wanted.changed() => false,
        result = tokio::time::timeout(Duration::from_secs(120), run) => {
            match result {
                Ok(Ok(true)) | Ok(Err(InstanceError::NotRunning)) => {}
                _ => {
                    tracing::warn!(instance = %account.id, "native shared-project conversations could not be synchronized");
                }
            }
            true
        }
    }
}
