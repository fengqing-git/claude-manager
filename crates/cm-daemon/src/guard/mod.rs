//! The git guard in the background service (see docs/git-guard.md). It starts with the
//! daemon, follows which shared folders an account may change and whether that account
//! runs, turns what the guard does into notices, and answers `guard.list` and
//! `guard.restore`.

mod notices;
mod writers;

use std::sync::Arc;
use std::time::Duration;

use cm_gitguard::{Guard, GuardOptions, GuardedFolder, Item, ItemKind, ItemState, RestoreError};
use cm_platform::Paths;
use cm_proto::{ApiError, ErrorCode, Event, GuardItem, GuardItemKind, GuardItemState, GuardTarget};
use tokio::sync::broadcast::error::RecvError;

use self::notices::Notices;
use crate::daemon::Daemon;
use crate::errors::{Chain, internal};
use crate::events::EventBus;

/// How often held-back notices are announced and the folder list is checked anyway.
const TICK: Duration = Duration::from_secs(10);

pub(crate) struct GitGuard {
    guard: Guard,
    notices: Arc<Notices>,
}

/// Starts the guard over the data folder. Without it, shared repositories are unguarded;
/// that is logged as an error rather than stopping the daemon.
pub(crate) async fn start(
    paths: &Paths,
    home: &std::path::Path,
    events: EventBus,
) -> Option<Arc<GitGuard>> {
    let options = GuardOptions {
        data_dir: paths.data_dir().join("guard"),
        global_config: cm_gitguard::global_config_files(home),
        home: home.to_owned(),
    };
    let notices = Arc::new(Notices::new(events));
    let reporter = Arc::clone(&notices);
    let started = tokio::task::spawn_blocking(move || {
        Guard::start(options, move |report| reporter.report(report))
    })
    .await;
    match started {
        Ok(Ok(guard)) => Some(Arc::new(GitGuard { guard, notices })),
        Ok(Err(error)) => {
            tracing::error!(error = %Chain(&error), "the git guard could not start; shared repositories are not guarded");
            None
        }
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the git guard could not start; shared repositories are not guarded");
            None
        }
    }
}

/// Keeps the guard's folder list current until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let Some(guard) = daemon.guard.clone() else {
        return;
    };
    let daemon = Arc::clone(daemon);
    let mut events = daemon.events.subscribe();
    tokio::spawn(async move {
        let mut last = None;
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                () = daemon.shutdown.cancelled() => break,
                _ = tick.tick() => {
                    guard.notices.flush();
                    sync(&daemon, &guard, &mut last).await;
                }
                event = events.recv() => match event {
                    Ok(event) if !is_relevant(&event) => {}
                    Err(RecvError::Closed) => break,
                    // A relevant change, or events were missed.
                    Ok(_) | Err(RecvError::Lagged(_)) => sync(&daemon, &guard, &mut last).await,
                },
            }
        }
    });
}

/// Stops the guard once the accounts are down. A folder an account could change until then
/// is checked again at the next start.
pub(crate) async fn stop(daemon: &Daemon) {
    let Some(guard) = daemon.guard.clone() else {
        return;
    };
    if let Err(error) = tokio::task::spawn_blocking(move || guard.guard.stop()).await {
        tracing::warn!(error = %Chain(&error), "the git guard did not stop cleanly");
    }
}

fn is_relevant(event: &Event) -> bool {
    matches!(
        event,
        Event::InstanceStatus(_)
            | Event::InstanceChanged(_)
            | Event::InstanceRemoved(_)
            | Event::FolderChanged(_)
            | Event::FolderRemoved(_)
    )
}

async fn sync(daemon: &Daemon, guard: &Arc<GitGuard>, last: &mut Option<Vec<GuardedFolder>>) {
    let found = match writers::guarded_folders(daemon).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not tell the git guard which folders to guard");
            return;
        }
    };
    guard.notices.set_accounts(found.accounts);
    if last.as_ref() == Some(&found.folders) {
        return;
    }
    *last = Some(found.folders.clone());
    let guard = Arc::clone(guard);
    let folders = found.folders;
    if let Err(error) = tokio::task::spawn_blocking(move || guard.guard.set_folders(folders)).await
    {
        tracing::warn!(error = %Chain(&error), "the git guard could not take the folder list");
    }
}

fn guard(daemon: &Daemon) -> Result<Arc<GitGuard>, ApiError> {
    daemon
        .guard
        .clone()
        .ok_or_else(|| ApiError::internal("the git guard is not running; see the log"))
}

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<GuardItem>, ApiError> {
    let guard = guard(daemon)?;
    let items = tokio::task::spawn_blocking(move || guard.guard.items())
        .await
        .map_err(|error| internal("could not list the git guard's items", &error))?;
    Ok(items.iter().take(200).map(view).collect())
}

pub(crate) async fn restore(daemon: &Daemon, params: GuardTarget) -> Result<GuardItem, ApiError> {
    if params.id.is_empty()
        || params.id.len() > 20
        || !params.id.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ApiError::not_found("guard item", &params.id));
    }
    let guard = guard(daemon)?;
    let id = params.id;
    let restored = tokio::task::spawn_blocking(move || guard.guard.restore(&id))
        .await
        .map_err(|error| internal("could not put a git guard item back", &error))?;
    match restored {
        Ok(item) => Ok(view(&item)),
        Err(RestoreError::NotFound(id)) => Err(ApiError::not_found("guard item", id)),
        Err(RestoreError::NotRestorable { id, state }) => Err(ApiError::new(
            ErrorCode::GuardNotRestorable,
            format!("item {id} cannot be put back"),
        )
        .with_param("id", id)
        .with_param("state", state_name(state))),
        Err(RestoreError::Changed { path, saved }) => Err(ApiError::new(
            ErrorCode::GuardFileChanged,
            "the file changed after the guard took the change out",
        )
        .with_param("path", path.display())
        .with_param("saved", saved.display())),
        Err(error @ RestoreError::Io(_)) => {
            Err(internal("could not put a git guard item back", &error))
        }
    }
}

fn state_name(state: ItemState) -> &'static str {
    match state {
        ItemState::Quarantined => "quarantined",
        ItemState::Restored => "restored",
        ItemState::Expired => "expired",
    }
}

fn view(item: &Item) -> GuardItem {
    GuardItem {
        id: item.id.clone(),
        time: item.time,
        kind: match item.kind {
            ItemKind::Config => GuardItemKind::Config,
            ItemKind::Hook => GuardItemKind::Hook,
            ItemKind::Link => GuardItemKind::Link,
        },
        folder: item.folder.display().to_string(),
        repo: item.repo.display().to_string(),
        path: item.path.display().to_string(),
        details: item.details.clone(),
        accounts: item.accounts.clone(),
        state: match item.state {
            ItemState::Quarantined => GuardItemState::Quarantined,
            ItemState::Restored => GuardItemState::Restored,
            ItemState::Expired => GuardItemState::Expired,
        },
        restorable: item.restorable,
    }
}
