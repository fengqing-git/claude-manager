//! Shared folders that cannot be used when the daemon starts, such as one on an external disk
//! that mounts only after the computer started again: once the folder is back, the accounts that
//! see it get it, and their conversation view its projects, whether they start afterwards or
//! already run. Before, they went without it until the shared folders changed, so `claude
//! --resume` of a conversation made there said it found none. The same for a folder that is
//! gone only when an account's Linux starts, and for one the daemon cannot open for a while.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use std::os::unix::fs::PermissionsExt;

use cm_daemon::Endpoints;
use cm_instance::testing::FakeVm;
use cm_proto::{
    Event, FolderCause, FolderState, FolderView, InstancePatch, StartInstance, UpdateInstance,
    method,
};
use common::real::{RealDaemon, exit_ip_service};
use common::{canonical, next_event, project_dir};
use tempfile::TempDir;

/// Longer than `common::WAIT`: the folders are looked at again on a timer.
const BACK_WITHIN: Duration = Duration::from_secs(30);

/// Whether Linux gets `folder` and the account's conversation view takes its projects from the
/// library, in the newest shares the VM was given.
fn sees(vm: &FakeVm, folder: &Path) -> bool {
    let sets = vm.share_sets.lock().unwrap();
    let Some(shares) = sets.last() else {
        return false;
    };
    let is_bound = shares.0.values().any(|dir| dir.host_path == folder);
    let is_in_view = shares
        .0
        .values()
        .filter_map(|dir| dir.conversations.as_ref())
        .any(|view| {
            view.rules
                .folders
                .iter()
                .any(|known| Path::new(&known.host_path) == folder)
        });
    is_bound && is_in_view
}

async fn wait_until_seen(vm: &FakeVm, folder: &Path) {
    let deadline = tokio::time::Instant::now() + BACK_WITHIN;
    while !sees(vm, folder) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the account never got {} back",
            folder.display()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

struct Restarted {
    daemon: RealDaemon,
    /// Kept so the folder is removed at the end.
    _project: TempDir,
    /// Where the folder is shared from, canonical.
    folder: PathBuf,
    /// Where it sits while its disk is "not mounted".
    away: PathBuf,
}

/// A daemon with "Work", whose conversations are synced, sharing a folder that is gone when the
/// daemon starts again, as a disk not mounted yet when the computer starts.
async fn restarted_without_the_folder() -> Restarted {
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: ids[0],
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let project = project_dir();
    common::share(&client, project.path(), ids[0]).await;
    let folder = canonical(project.path());
    let away = project.path().with_extension("unmounted");
    std::fs::rename(project.path(), &away).unwrap();
    drop(client);
    let daemon = daemon
        .restart(Endpoints {
            exit_ip: exit_ip_service(),
            ..Endpoints::unchecked()
        })
        .await;
    Restarted {
        daemon,
        _project: project,
        folder,
        away,
    }
}

fn start() -> StartInstance {
    StartInstance {
        instance: "Work".into(),
        wait: true,
    }
}

#[tokio::test]
async fn an_account_started_after_the_disk_is_back_gets_the_folder() {
    let restarted = restarted_without_the_folder().await;
    let client = restarted.daemon.client().await;
    std::fs::rename(&restarted.away, &restarted.folder).unwrap();

    client.call::<method::InstanceStart>(start()).await.unwrap();
    wait_until_seen(&restarted.daemon.last_vm(), &restarted.folder).await;
    restarted.daemon.stop().await;
}

/// The folder was there when the daemon handed it to the account but gone when the account's
/// Linux started (a network volume that dropped, a disk unplugged for a while): once it is
/// back, the running account mounts it by itself.
#[tokio::test]
async fn a_running_account_mounts_a_folder_that_was_gone_when_it_started() {
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: ids[0],
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    let project = project_dir();
    common::share(&client, project.path(), ids[0]).await;
    let folder = canonical(project.path());
    let away = project.path().with_extension("unmounted");
    std::fs::rename(project.path(), &away).unwrap();
    client.call::<method::InstanceStart>(start()).await.unwrap();
    let vm = daemon.last_vm();
    assert!(!sees(&vm, &folder), "the folder is not there yet");

    std::fs::rename(&away, &folder).unwrap();
    wait_until_seen(&vm, &folder).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_running_account_gets_the_folder_once_the_disk_is_back() {
    let restarted = restarted_without_the_folder().await;
    let client = restarted.daemon.client().await;
    client.call::<method::InstanceStart>(start()).await.unwrap();
    let vm = restarted.daemon.last_vm();
    assert!(!sees(&vm, &restarted.folder), "the folder is not there yet");

    std::fs::rename(&restarted.away, &restarted.folder).unwrap();
    wait_until_seen(&vm, &restarted.folder).await;
    restarted.daemon.stop().await;
}

/// Whether the newest shares the VM was given hold `folder`.
fn is_bound(vm: &FakeVm, folder: &Path) -> bool {
    let sets = vm.share_sets.lock().unwrap();
    sets.last()
        .is_some_and(|shares| shares.0.values().any(|dir| dir.host_path == folder))
}

/// Takes every permission off a folder until dropped, so the daemon gets `EACCES` opening it:
/// the same to the daemon as macOS refusing it for a while (`EPERM`, as users
/// reported), which a test cannot cause.
struct Locked<'a>(&'a Path);

impl<'a> Locked<'a> {
    fn new(folder: &'a Path) -> Self {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o000)).unwrap();
        Self(folder)
    }
}

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(self.0, std::fs::Permissions::from_mode(0o755));
    }
}

fn shown(event: &Event, folder: &Path) -> Option<FolderView> {
    match event {
        Event::FolderChanged(view) if Path::new(&view.path) == folder => Some(view.clone()),
        _ => None,
    }
}

#[tokio::test]
async fn a_folder_that_cannot_be_opened_for_a_while_shows_since_when_and_comes_back() {
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let project = project_dir();
    common::share(&client, project.path(), ids[0]).await;
    let folder = canonical(project.path());
    client.call::<method::InstanceStart>(start()).await.unwrap();
    let vm = daemon.last_vm();
    assert!(is_bound(&vm, &folder));
    let mut events = client.subscribe(None).await.unwrap();

    let locked = Locked::new(&folder);
    let out = next_event(&mut events, |event| {
        shown(event, &folder).is_some_and(|view| view.state == FolderState::Inaccessible)
    })
    .await;
    let issue = shown(&out, &folder).and_then(|view| view.issue).unwrap();
    assert_eq!(issue.cause, Some(FolderCause::NoPermission));
    assert_eq!(
        issue.os_error.map(|error| error.code).as_deref(),
        Some("EACCES")
    );
    assert!(
        issue.unreachable_since.is_some(),
        "unreachable since it was first found so"
    );
    let listed = client.call::<method::FolderList>(()).await.unwrap();
    assert!(
        listed.iter().any(|view| view
            .issue
            .as_ref()
            .is_some_and(|issue| issue.unreachable_since.is_some())),
        "the list says so too"
    );

    drop(locked);
    let back = next_event(&mut events, |event| {
        shown(event, &folder).is_some_and(|view| view.state == FolderState::Ok)
    })
    .await;
    assert_eq!(shown(&back, &folder).and_then(|view| view.issue), None);
    assert!(is_bound(&vm, &folder), "the running account still has it");
    daemon.stop().await;
}

/// A change to the shared folders while one cannot be opened leaves it out of the accounts; once
/// it opens again they get it back by themselves.
#[tokio::test]
async fn a_folder_left_out_while_it_could_not_be_opened_comes_back_by_itself() {
    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let project = project_dir();
    common::share(&client, project.path(), ids[0]).await;
    let folder = canonical(project.path());
    client.call::<method::InstanceStart>(start()).await.unwrap();
    let vm = daemon.last_vm();

    let locked = Locked::new(&folder);
    let other = project_dir();
    common::share(&client, other.path(), ids[0]).await;
    assert!(is_bound(&vm, &canonical(other.path())));
    assert!(
        !is_bound(&vm, &folder),
        "left out while it cannot be opened"
    );

    drop(locked);
    let deadline = tokio::time::Instant::now() + BACK_WITHIN;
    while !is_bound(&vm, &folder) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the account never got the folder back"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.stop().await;
}
