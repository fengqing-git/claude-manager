//! Shared folders that cannot be used when the accounts' targets are worked out, such as one on
//! an external or network disk that mounts after the daemon started with the computer, are left
//! out of those targets. They are looked at again every few seconds, and once one can be used,
//! the accounts that see it get it, running or not. A folder that stops being usable is only
//! noted: a disk that does not answer for a moment must not pull a folder out from under a
//! running session, so it waits for the next change as before. Each folder that stops or starts
//! being usable is logged once with the system's error, and Shared Folders hears of it at once.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::Event;
use cm_store::FolderRecord;
use jiff::Timestamp;

use super::{Unusable, sync, target, unusable};
use crate::daemon::Daemon;
use crate::runtime::SharingTarget;
use crate::views;

/// Looks at the shared folders every `every` until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>, every: Duration) {
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = daemon.shutdown.cancelled() => break,
                _ = tick.tick() => {
                    if look(&daemon).await {
                        sync(&daemon).await;
                    }
                }
            }
        }
    });
}

/// Whether some account should now see a folder it was not given, or was not told of every folder
/// that holds accounts' disks. Notes each folder that stops or starts being usable.
async fn look(daemon: &Daemon) -> bool {
    let loaded = daemon
        .store
        .call(|store| Ok((store.list_instances()?, store.list_folders()?)))
        .await;
    let Ok((instances, records)) = loaded else {
        return false;
    };
    let rules = daemon.folder_rules();
    let checked = tokio::task::spawn_blocking(move || {
        records
            .into_iter()
            .map(|record| {
                let why = unusable(&record, &rules);
                (record, why)
            })
            .collect::<Vec<_>>()
    })
    .await;
    let Ok(checked) = checked else {
        return false;
    };
    note(daemon, &checked).await;
    let usable: Vec<FolderRecord> = checked
        .into_iter()
        .filter(|(_, why)| why.is_none())
        .map(|(record, _)| record)
        .collect();
    let disk_roots = daemon.disk_locations.roots();
    let mut are_disks_new = false;
    let mut wanted = BTreeSet::new();
    for instance in &instances {
        let Some(handle) = daemon.instances.get(instance.id) else {
            continue;
        };
        let Some(sharing) = handle.account().and_then(|account| account.sharing()) else {
            continue;
        };
        let now = target(instance, &usable, false);
        let asked = sharing.wanted();
        are_disks_new |= asked
            .as_ref()
            .is_some_and(|asked| asked.disk_roots != disk_roots);
        wanted.extend(left_out(asked.as_ref(), &now));
    }
    for path in &wanted {
        tracing::info!(folder = %path.display(), "a shared folder can be used now; giving it to the accounts that see it");
    }
    are_disks_new || !wanted.is_empty()
}

/// The folders an account sees now that it was not asked to have.
fn left_out(asked: Option<&SharingTarget>, now: &SharingTarget) -> Vec<PathBuf> {
    now.folders
        .iter()
        .filter(|folder| !asked.is_some_and(|asked| asked.folders.contains(folder)))
        .map(|folder| folder.path.clone())
        .collect()
}

/// Logs each folder some account sees that stopped or started being usable, and shows it.
async fn note(daemon: &Daemon, checked: &[(FolderRecord, Option<Unusable>)]) {
    let seen = checked
        .iter()
        .filter(|(record, _)| !record.instances.is_empty())
        .map(|(record, why)| (record.folder.id, record.folder.path.as_str(), why.as_ref()));
    let turns = daemon.folder_outages.observe(seen, Timestamp::now());
    for turn in &turns {
        turn.log();
    }
    let turned: Vec<FolderRecord> = checked
        .iter()
        .filter(|(record, _)| turns.iter().any(|turn| turn.folder() == record.folder.id))
        .map(|(record, _)| record.clone())
        .collect();
    if turned.is_empty() {
        return;
    }
    match views::folder_views(daemon, turned).await {
        Ok(views) => {
            for view in views {
                daemon.events.publish(Event::FolderChanged(view));
            }
        }
        Err(error) => tracing::warn!(code = %error.code, "could not show a shared folder's change"),
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::{FolderIdentity, SessionSharing};

    use super::*;
    use crate::runtime::TargetFolder;

    fn folder(path: &str, read_only: bool) -> TargetFolder {
        TargetFolder {
            path: PathBuf::from(path),
            identity: FolderIdentity {
                file_id: 1,
                birth_ns: 1,
            },
            read_only,
        }
    }

    fn target(folders: Vec<TargetFolder>) -> SharingTarget {
        SharingTarget {
            folders,
            sharing: SessionSharing::Off,
            disk_roots: Vec::new(),
        }
    }

    #[test]
    fn only_folders_the_account_was_not_given_count() {
        let asked = target(vec![folder("/Volumes/Disk/app", false)]);
        let now = target(vec![
            folder("/Users/me/notes", false),
            folder("/Volumes/Disk/app", false),
        ]);
        assert_eq!(
            left_out(Some(&asked), &now),
            [PathBuf::from("/Users/me/notes")]
        );
        assert!(left_out(Some(&now), &now).is_empty());
        assert_eq!(left_out(None, &now).len(), 2, "never given anything");
    }

    #[test]
    fn a_folder_that_stopped_being_usable_is_not_taken_away() {
        let asked = target(vec![
            folder("/Users/me/notes", false),
            folder("/Volumes/Disk/app", false),
        ]);
        let now = target(vec![folder("/Users/me/notes", false)]);
        assert!(left_out(Some(&asked), &now).is_empty());
    }

    #[test]
    fn a_folder_given_read_only_that_may_now_be_changed_counts() {
        let asked = target(vec![folder("/Users/me/notes", true)]);
        let now = target(vec![folder("/Users/me/notes", false)]);
        assert_eq!(
            left_out(Some(&asked), &now),
            [PathBuf::from("/Users/me/notes")]
        );
    }
}
