//! Exporting a stopped account's Linux: the isolated worker reads who Claude Code is signed in
//! as, asks the gate, and copies nothing it refuses.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use cm_instance::{ExportedDisk, InstanceError};
use tokio_util::sync::CancellationToken;

use crate::fixture::Fixture;

/// A created, stopped account whose Linux is signed in with `email`, and an empty workspace.
async fn signed_in(email: Option<&str>) -> (Fixture, PathBuf) {
    let fixture = Fixture::new().created().await;
    fixture.hypervisor.os.lock().unwrap().signed_in_email = email.map(str::to_owned);
    let workspace = fixture.root.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    (fixture, workspace)
}

/// Exports through a gate that answers `allow`; the result and every address it was asked.
async fn export(
    fixture: &Fixture,
    workspace: PathBuf,
    allow: bool,
) -> (Result<ExportedDisk, InstanceError>, Vec<Option<String>>) {
    let asked = Mutex::new(Vec::new());
    let gate = |email: Option<&str>| {
        asked.lock().unwrap().push(email.map(str::to_owned));
        allow
    };
    let result = fixture
        .runtime
        .export_disk_without_sessions(workspace, &CancellationToken::new(), None, &gate)
        .await;
    (result, asked.into_inner().unwrap())
}

/// The one worker that ran was stopped, and only the account's own folder is left.
fn assert_worker_removed(fixture: &Fixture) {
    assert_eq!(fixture.hypervisor.launches(), 1, "only the worker ran");
    let worker = fixture.hypervisor.last_vm();
    assert!(worker.is_stopped());
    assert_eq!(worker.force_stops.load(Ordering::SeqCst), 1);
    // It finds the workspace among its shared folders.
    assert_eq!(*worker.admitted_after.lock().unwrap(), Some(0));
    let left: Vec<String> = std::fs::read_dir(fixture.root.join("instances"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, [fixture.runtime.id().to_string()]);
}

#[tokio::test]
async fn a_refused_sign_in_stops_the_worker_before_anything_is_copied() {
    let (fixture, workspace) = signed_in(Some(" Seat@Example.COM ")).await;
    let (result, asked) = export(&fixture, workspace, false).await;
    assert!(
        matches!(result, Err(InstanceError::CopyRestricted)),
        "{result:?}"
    );
    assert_eq!(
        asked,
        [Some("Seat@Example.COM".to_owned())],
        "asked once, with the address the worker read"
    );
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.archive_copier_runs(true), 1);
    assert_eq!(os.archive_copier_runs(false), 0, "the copier never copied");
    drop(os);
    assert_worker_removed(&fixture);
}

#[tokio::test]
async fn an_allowed_sign_in_goes_on_to_the_copy() {
    let (fixture, workspace) = signed_in(None).await;
    let (result, asked) = export(&fixture, workspace, true).await;
    assert_eq!(asked, [None], "asked also when nobody is signed in");
    let os = fixture.hypervisor.os.lock().unwrap();
    assert_eq!(os.archive_copier_runs(true), 1);
    assert_eq!(os.archive_copier_runs(false), 1);
    drop(os);
    // The fake guest has no disks to copy.
    assert!(
        matches!(result, Err(InstanceError::GuestCommand { .. })),
        "{result:?}"
    );
    assert_worker_removed(&fixture);
}

#[tokio::test]
async fn a_worker_with_a_foreign_host_key_never_gets_the_workspace() {
    let (fixture, workspace) = signed_in(None).await;
    fixture.hypervisor.behavior.lock().unwrap().foreign_host_key = true;
    tokio::select! {
        (result, _) = export(&fixture, workspace, true) => panic!("{result:?}"),
        worker = fixture.first_vm_after_some_tries() => {
            assert_eq!(*worker.admitted_after.lock().unwrap(), None);
        }
    }
}
