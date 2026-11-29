//! Shared folders that the collaboration of accounts changes by itself (`docs/delegation.md`
//! 〈自動共用資料夾〉): an account about to work on a task gets the task's folder, able to
//! change it, just before it starts. Only that folder record, the one the main account works
//! in, and never anything around it; it must still be the folder that was shared, and the
//! folder rules must still allow it. The access row keeps which task changed it.

use cm_model::{FolderId, InstanceId};
use cm_proto::{Event, FolderCause};
use cm_store::{FolderRecord, TaskChange, TaskShare};
use jiff::Timestamp;

use super::{Unusable, sync, unusable};
use crate::daemon::Daemon;
use crate::views;

/// Why `record` cannot be given to another account now, said with what to do; `Ok` when it can.
pub(crate) async fn shareable(daemon: &Daemon, record: FolderRecord) -> Result<(), String> {
    let rules = daemon.folder_rules();
    let path = record.folder.path.clone();
    let why = tokio::task::spawn_blocking(move || unusable(&record, &rules))
        .await
        .map_err(|_| format!("Claude Manager could not check {path}"))?;
    match why {
        None => Ok(()),
        Some(why) => Err(refusal(&path, &why)),
    }
}

fn refusal(path: &str, why: &Unusable) -> String {
    let errno = why.errno.as_deref().unwrap_or("no error number");
    match (why.why, why.cause) {
        ("missing", Some(FolderCause::DiskMissing)) => {
            format!("{path} is on a disk that is not connected now; connect it")
        }
        ("missing", _) => format!(
            "{path} is not on this computer now (on a disk that is not connected?); connect it"
        ),
        ("changed", _) => {
            format!("another folder now sits at {path}; share it again in Claude Manager")
        }
        ("inaccessible", Some(FolderCause::Refused)) => format!(
            "macOS refuses Claude Manager's background service access to {path} ({errno}): a \
             privacy setting, security software or a passing refusal; try again once it opens"
        ),
        ("inaccessible", Some(FolderCause::NoPermission)) => format!(
            "the user on this computer has no permission for {path} ({errno}); give them read \
             and write access in Finder's Get Info"
        ),
        ("inaccessible", _) => format!(
            "Claude Manager cannot open {path} now ({errno}); the disk may not be answering"
        ),
        _ => format!("{path} may no longer be shared with accounts"),
    }
}

/// Lets `account` see and change `folder` for `task`: at once while its Linux runs, else from
/// its next start. `None` when it may change the folder already, which changes nothing.
pub(crate) async fn share_for_task(
    daemon: &Daemon,
    folder: FolderId,
    account: InstanceId,
    task: TaskShare,
) -> Result<Option<TaskChange>, String> {
    let record = daemon
        .store
        .call(move |store| store.folder(folder))
        .await
        .map_err(|error| error.message)?
        .ok_or("the task's folder is no longer shared")?;
    if record.can_write(account) {
        return Ok(None);
    }
    let path = record.folder.path.clone();
    shareable(daemon, record).await?;
    let (leader, job, label) = (task.leader, task.job.clone(), task.label.clone());
    let change = daemon
        .store
        .call(move |store| store.share_folder_for_task(folder, account, &task, Timestamp::now()))
        .await
        .map_err(|error| error.message)?;
    let Some(change) = change else {
        return Ok(None);
    };
    tracing::info!(
        folder = %path,
        instance = %account,
        %leader,
        %job,
        %label,
        ?change,
        "a task changed an account's access to a folder so it can work there"
    );
    if let Ok(Some(record)) = daemon.store.call(move |store| store.folder(folder)).await
        && let Ok(view) = views::folder_view_of(daemon, record).await
    {
        daemon.events.publish(Event::FolderChanged(view));
    }
    sync(daemon).await;
    Ok(Some(change))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(why: &'static str, cause: Option<FolderCause>, errno: Option<&str>) -> Unusable {
        Unusable {
            why,
            cause,
            errno: errno.map(str::to_owned),
        }
    }

    #[test]
    fn a_refusal_names_the_system_error_and_never_only_the_privacy_settings() {
        let refused = refusal(
            "/Volumes/Disk/app",
            &why("inaccessible", Some(FolderCause::Refused), Some("EPERM")),
        );
        assert!(refused.contains("(EPERM)"), "{refused}");
        assert!(refused.contains("security software"), "{refused}");
        let locked = refusal(
            "/Volumes/Disk/app",
            &why(
                "inaccessible",
                Some(FolderCause::NoPermission),
                Some("EACCES"),
            ),
        );
        assert!(locked.contains("no permission"), "{locked}");
        assert!(!locked.contains("privacy"), "{locked}");
        let gone = refusal(
            "/Volumes/Disk/app",
            &why("missing", Some(FolderCause::DiskMissing), None),
        );
        assert!(gone.contains("disk that is not connected"), "{gone}");
    }
}
