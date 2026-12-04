//! Building the entities clients see.

use std::collections::BTreeMap;

use cm_model::{FolderId, Instance, InstanceId};
use cm_proto::{
    ApiError, BrowserStatus, DesktopApp, DesktopWanted, FolderTaskChange, FolderTaskShare,
    FolderView, InstanceView, PROTOCOL_VERSION, Snapshot, SystemStatus, VERSION,
};
use cm_store::{FolderRecord, TaskChange, TaskShare};
use jiff::Timestamp;

use crate::daemon::Daemon;
use crate::errors::api;
use crate::folder_health::folder_health;

/// The account as clients see it. Whether the company manages its proxy only shapes what is
/// shown; the daemon refuses changes either way, so a failed lookup shows it as an ordinary
/// account.
pub(crate) async fn instance_view(daemon: &Daemon, instance: Instance) -> InstanceView {
    let (id, proxy) = (instance.id, instance.proxy_id);
    let flags = daemon
        .store
        .call(move |store| {
            let is_hidden = match proxy {
                Some(proxy) => store.is_proxy_hidden(proxy)?,
                None => false,
            };
            Ok((is_hidden, store.is_company_managed(id)?))
        })
        .await;
    let (is_hidden, is_managed) = flags.unwrap_or_else(|error| {
        tracing::warn!(instance = %id, code = %error.code, "could not tell whether an account is managed");
        (false, false)
    });
    view(daemon, instance, is_hidden, is_managed)
}

pub(crate) async fn instance_views(daemon: &Daemon) -> Result<Vec<InstanceView>, ApiError> {
    let (instances, hidden, managed) = daemon
        .store
        .call(|store| {
            Ok((
                store.list_instances()?,
                store.hidden_proxies()?,
                store.company_managed()?,
            ))
        })
        .await?;
    Ok(instances
        .into_iter()
        .map(|instance| {
            let is_hidden = instance.proxy_id.is_some_and(|id| hidden.contains(&id));
            let is_managed = managed.contains(&instance.id);
            view(daemon, instance, is_hidden, is_managed)
        })
        .collect())
}

/// `is_hidden`: the account's proxy is hidden; `is_managed`: the company manages it through
/// the monitoring list, whatever proxy it has now.
fn view(
    daemon: &Daemon,
    mut instance: Instance,
    is_hidden: bool,
    is_managed: bool,
) -> InstanceView {
    let proxy_hidden = is_hidden || is_managed;
    // A correction names the real exit address, which is most often the hidden proxy's own.
    if proxy_hidden {
        instance.proxy_location_override = None;
    }
    InstanceView {
        status: daemon.instances.status(instance.id),
        instance,
        proxy_hidden,
        managed: is_managed,
    }
}

/// Checks each folder on disk, so this runs on a blocking thread.
pub(crate) async fn folder_views(
    daemon: &Daemon,
    records: Vec<FolderRecord>,
) -> Result<Vec<FolderView>, ApiError> {
    let known = Known::read(daemon).await?;
    tokio::task::spawn_blocking(move || {
        records
            .into_iter()
            .map(|record| folder_view(record, &known))
            .collect()
    })
    .await
    .map_err(api)
}

pub(crate) async fn folder_view_of(
    daemon: &Daemon,
    record: FolderRecord,
) -> Result<FolderView, ApiError> {
    let known = Known::read(daemon).await?;
    tokio::task::spawn_blocking(move || folder_view(record, &known))
        .await
        .map_err(api)
}

/// What folder views take from beside the folders themselves.
struct Known {
    /// Whose own folder each recorded path is.
    owners: BTreeMap<String, InstanceId>,
    /// What collaboration tasks changed about each folder's access.
    tasks: BTreeMap<FolderId, Vec<FolderTaskShare>>,
    /// Since when the daemon keeps finding each folder it still finds unusable.
    unreachable_since: BTreeMap<FolderId, Timestamp>,
}

impl Known {
    async fn read(daemon: &Daemon) -> Result<Self, ApiError> {
        let (workspaces, shares) = daemon
            .store
            .call(|store| Ok((store.list_workspaces()?, store.folder_task_shares()?)))
            .await?;
        let mut tasks: BTreeMap<FolderId, Vec<FolderTaskShare>> = BTreeMap::new();
        for share in shares {
            tasks
                .entry(share.folder)
                .or_default()
                .push(FolderTaskShare {
                    instance: share.instance,
                    change: match share.change {
                        TaskChange::Shared => FolderTaskChange::Shared,
                        TaskChange::MadeWritable => FolderTaskChange::MadeWritable,
                    },
                    leader: share.task.leader,
                    label: task_label(&share.task),
                    job: share.task.job,
                    at: share.at,
                });
        }
        Ok(Self {
            owners: workspaces
                .into_iter()
                .map(|record| (record.path, record.instance))
                .collect(),
            tasks,
            unreachable_since: daemon.folder_outages.since(),
        })
    }
}

/// How the folder settings name the task that changed an account's access: by the title it had.
/// A share recorded before titles were kept names the task's number, which people never see.
fn task_label(task: &TaskShare) -> String {
    let is_number = task.label.strip_prefix("T-").is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    });
    if is_number {
        String::new()
    } else {
        task.label.clone()
    }
}

fn folder_view(record: FolderRecord, known: &Known) -> FolderView {
    let health = folder_health(&record.folder);
    let since = known.unreachable_since.get(&record.folder.id).copied();
    FolderView {
        state: health.state,
        issue: health.issue(since),
        workspace_of: known.owners.get(&record.folder.path).copied(),
        shared_for_tasks: known
            .tasks
            .get(&record.folder.id)
            .cloned()
            .unwrap_or_default(),
        id: record.folder.id,
        path: record.folder.path,
        instances: record.instances,
        read_only: record.read_only,
        created_at: record.folder.created_at,
    }
}

pub(crate) fn system_status(daemon: &Daemon) -> SystemStatus {
    let statuses: Vec<_> = daemon
        .instances
        .all()
        .iter()
        .map(|handle| handle.status())
        .collect();
    let count = |predicate: &dyn Fn(&cm_proto::InstanceStatus) -> bool| {
        u32::try_from(statuses.iter().filter(|status| predicate(status)).count())
            .unwrap_or(u32::MAX)
    };
    SystemStatus {
        daemon_version: VERSION.to_owned(),
        protocol: PROTOCOL_VERSION,
        pid: std::process::id(),
        profile: daemon.profile(),
        runtime: daemon.runtime,
        started_at: daemon.started_at,
        recovered_from_crash: daemon.recovered_from_crash,
        instances: count(&|_| true),
        running: count(&|status| status.state.is_active()),
        sessions: statuses.iter().map(|status| status.sessions).sum(),
        data_dir: daemon.paths.data_dir().display().to_string(),
        log_dir: daemon.paths.log_dir().display().to_string(),
    }
}

/// Everything at once; with `only`, the account list holds just that account.
pub(crate) async fn snapshot(
    daemon: &Daemon,
    only: Option<InstanceId>,
) -> Result<Snapshot, ApiError> {
    let mut instances = instance_views(daemon).await?;
    if let Some(id) = only {
        instances.retain(|view| view.instance.id == id);
    }
    let (proxies, folders) = daemon
        .store
        .call(|store| Ok((store.list_proxies()?, store.list_folders()?)))
        .await?;
    let mut logins = daemon.logins.pending();
    if let Some(id) = only {
        logins.retain(|request| request.instance == id);
    }
    let mut browsers = Vec::with_capacity(instances.len());
    for view in &instances {
        // Where the accounts' browser is in their Linux, none runs on this computer.
        browsers.push(if daemon.guest_browser.is_active() {
            BrowserStatus::stopped(view.instance.id)
        } else {
            daemon.browsers.status(view.instance.id).await
        });
    }
    let desktop_wanted = daemon
        .desktop
        .wanted()
        .into_iter()
        .filter(|wanted| only.is_none_or(|id| wanted.instance == id))
        .map(|wanted| DesktopWanted {
            instance: wanted.instance,
            app: DesktopApp::Chrome,
            from_guest: !wanted.is_persons,
        })
        .collect();
    Ok(Snapshot {
        system: system_status(daemon),
        instances,
        proxies,
        folders: folder_views(daemon, folders).await?,
        preferences: daemon.preferences.borrow().clone(),
        components: crate::handlers::components::current(daemon),
        logins,
        browsers,
        authorizations: daemon
            .authorizations
            .views()
            .into_iter()
            .filter(|authorization| only.is_none_or(|id| authorization.instance == id))
            .collect(),
        desktop_wanted,
        guest_browser: daemon.guest_browser.is_active(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(job: &str, label: &str) -> TaskShare {
        TaskShare {
            leader: InstanceId::generate(),
            job: job.into(),
            label: label.into(),
        }
    }

    #[test]
    fn a_folder_names_the_task_that_shared_it_by_title_never_by_number() {
        assert_eq!(task_label(&share("t7k2a", "Report")), "Report");
        assert_eq!(task_label(&share("t7k2a", "T-0012")), "");
        assert_eq!(task_label(&share("t7k2a", "T-12 notes")), "T-12 notes");
    }
}
