//! An account's Linux disk in a folder of the user's: nothing is made in its place while it is
//! away, it changes only while Linux is stopped, and no Linux sees such a folder.

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_instance::testing::{FakeVm, disk_location};
use cm_instance::{
    DiskLocation, FailureKind, InstanceError, InstanceEvent, InstanceState, Project, Rejection,
    StopCause, StopMode, WhoseAgy,
};
use tokio_util::sync::CancellationToken;

use crate::fixture::{Fixture, project};

/// An account yet to be created whose disk belongs in a location beside the data folder.
async fn in_a_location() -> (Fixture, DiskLocation) {
    let fixture = Fixture::new();
    let location = disk_location(&fixture.root);
    fixture
        .runtime
        .set_disk_location(Some(location.clone()))
        .await
        .unwrap();
    (fixture, location)
}

fn assert_missing<T: Debug>(result: Result<T, InstanceError>, location: &DiskLocation) {
    match result {
        Err(InstanceError::DiskLocationMissing { root, .. }) => assert_eq!(root, location.root),
        other => panic!("expected the location to be missing: {other:?}"),
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Every path below `folder`.
fn tree(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(tree(&path));
        }
        found.push(path);
    }
    found.sort();
    found
}

/// The host folders Linux is given now.
fn shared(vm: &FakeVm) -> Vec<PathBuf> {
    let sets = vm.share_sets.lock().unwrap();
    let current = sets.last().unwrap().0.values();
    let mut folders: Vec<_> = current.map(|share| share.host_path.clone()).collect();
    folders.sort();
    folders
}

#[tokio::test]
async fn only_the_disk_and_its_companions_are_in_the_location() {
    let (fixture, location) = in_a_location().await;
    let id = fixture.runtime.id().to_string();
    let folder = location.root.join(&id);
    fixture.runtime.create().await.unwrap();
    assert_eq!(fixture.runtime.disk_path(), folder.join("disk.img"));
    assert_eq!(names(&location.root), [id.as_str(), "location.json"]);
    assert_eq!(names(&folder), ["disk.img", "seed.img"]);
    assert_eq!(names(&fixture.instance_dir()), ["instance.json", "keys"]);

    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(fixture.hypervisor.last_vm().state_dir, folder);
    assert!(!fixture.instance_dir().join("vm").exists());
}

#[tokio::test]
async fn nothing_is_created_while_the_location_is_away() {
    let (fixture, location) = in_a_location().await;
    let away = fixture.root.join("away");
    std::fs::rename(&location.root, &away).unwrap();
    let before = tree(&fixture.root);
    assert_missing(fixture.runtime.check_disk_location().await, &location);
    assert_missing(fixture.runtime.create().await, &location);
    assert_eq!(tree(&fixture.root), before);
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::NotStarted)
    );

    std::fs::rename(&away, &location.root).unwrap();
    fixture.runtime.check_disk_location().await.unwrap();
    fixture.runtime.create().await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn linux_does_not_start_while_its_disk_is_away() {
    let (fixture, location) = in_a_location().await;
    fixture.runtime.create().await.unwrap();
    let away = fixture.root.join("away");
    std::fs::rename(&location.root, &away).unwrap();
    let before = tree(&fixture.root);
    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    let InstanceError::StartFailed(failure) = error else {
        panic!("unexpected error {error:?}")
    };
    assert_eq!(failure.kind, FailureKind::Launch);
    assert!(failure.message.contains("is not available"), "{failure}");
    assert_eq!(tree(&fixture.root), before);
    assert_eq!(fixture.hypervisor.launches(), 0);

    std::fs::rename(&away, &location.root).unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn a_disk_gone_from_the_data_folder_is_not_made_again() {
    let fixture = Fixture::new();
    fixture.runtime.create().await.unwrap();
    // As when a database from before the disk moved to a location is put back.
    std::fs::remove_dir_all(fixture.instance_dir().join("vm")).unwrap();
    let before = tree(&fixture.root);
    let error = fixture.runtime.ensure_ready().await.unwrap_err();
    assert!(
        matches!(&error, InstanceError::StartFailed(failure) if failure.kind == FailureKind::Launch),
        "{error:?}"
    );
    assert!(matches!(
        fixture.runtime.create().await,
        Err(InstanceError::AlreadyCreated)
    ));
    assert_eq!(tree(&fixture.root), before);
    assert_eq!(fixture.hypervisor.launches(), 0);
}

#[tokio::test]
async fn an_export_makes_nothing_while_the_disk_is_away() {
    let (fixture, location) = in_a_location().await;
    fixture.runtime.create().await.unwrap();
    let workspace = fixture.root.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::rename(&location.root, fixture.root.join("away")).unwrap();
    let before = tree(&fixture.root);
    let result = fixture
        .runtime
        .export_disk_without_sessions(
            workspace,
            &CancellationToken::new(),
            None,
            WhoseAgy::Ours,
            &|_| true,
        )
        .await;
    assert_missing(result, &location);
    assert_eq!(tree(&fixture.root), before);
}

#[tokio::test]
async fn the_location_changes_only_while_linux_is_stopped() {
    let (fixture, location) = in_a_location().await;
    let is_busy = |result: Result<(), InstanceError>| matches!(result, Err(InstanceError::Busy(_)));
    let (created, meanwhile) = tokio::join!(
        fixture.runtime.create(),
        fixture.runtime.set_disk_location(None)
    );
    created.unwrap();
    assert!(is_busy(meanwhile));
    fixture.runtime.ensure_ready().await.unwrap();
    assert!(is_busy(fixture.runtime.set_disk_location(None).await));
    // Saying again where it is changes nothing, so it is fine at any time.
    fixture
        .runtime
        .set_disk_location(Some(location.clone()))
        .await
        .unwrap();
    let disk = fixture.runtime.disk_path();
    assert!(disk.starts_with(&location.root));

    // At once after a stop, while the task that watched the VM may still look in.
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    fixture.runtime.set_disk_location(None).await.unwrap();
    assert_eq!(
        fixture.runtime.disk_path(),
        fixture.instance_dir().join("vm/disk.img")
    );
    fixture
        .runtime
        .set_disk_location(Some(location))
        .await
        .unwrap();
    assert_eq!(fixture.runtime.disk_path(), disk);
    fixture.runtime.ensure_ready().await.unwrap();
}

#[tokio::test]
async fn nothing_starts_or_makes_linux_while_it_is_kept_stopped() {
    let (fixture, location) = in_a_location().await;
    let runtime = &fixture.runtime;
    let is_busy = |result: Result<(), InstanceError>| matches!(result, Err(InstanceError::Busy(_)));
    let before = tree(&fixture.root);
    let kept = runtime.keep_stopped().await.unwrap();
    assert!(is_busy(runtime.create().await));
    // One disk goes to one place at a time.
    assert!(is_busy(runtime.keep_stopped().await.map(drop)));
    assert!(is_busy(runtime.create().await));
    assert_eq!(tree(&fixture.root), before);
    drop(kept);
    runtime.create().await.unwrap();

    let kept = runtime.keep_stopped().await.unwrap();
    assert!(is_busy(runtime.ensure_ready().await));
    assert_eq!(
        fixture.state(),
        InstanceState::Stopped(StopCause::NotStarted)
    );
    kept.set_disk_location(None);
    let in_data_folder = fixture.instance_dir().join("vm/disk.img");
    assert_eq!(runtime.disk_path(), in_data_folder);
    kept.set_disk_location(Some(location));
    assert_eq!(fixture.hypervisor.launches(), 0);
    drop(kept);
    runtime.ensure_ready().await.unwrap();
    assert!(is_busy(runtime.keep_stopped().await.map(drop)));
}

#[tokio::test]
async fn what_waits_to_start_linux_again_never_starts_it_from_a_disk_that_moves() {
    let fixture = Fixture::new().ready().await;
    let runtime = &fixture.runtime;
    let mut states = runtime.state();
    // As when an app is opening while the account is stopped and then moved: whoever comes
    // first keeps the other out.
    let (kept, opened) = tokio::join!(
        async {
            runtime.stop(StopMode::Force).await.unwrap();
            runtime.keep_stopped().await
        },
        async {
            states
                .wait_for(|state| !matches!(state, InstanceState::Ready { .. }))
                .await
                .unwrap();
            runtime.ensure_ready().await
        }
    );
    assert_ne!(opened.is_ok(), kept.is_ok());
    let launches = if opened.is_ok() { 2 } else { 1 };
    assert_eq!(fixture.hypervisor.launches(), launches);
}

#[tokio::test]
async fn a_folder_around_a_new_location_is_shared_again_after_a_restart() {
    let mut fixture = Fixture::new().ready().await;
    let (disk, work) = (fixture.root.join("disk"), fixture.root.join("work"));
    std::fs::create_dir(&disk).unwrap();
    std::fs::create_dir(&work).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&disk, false), project(&work, false)])
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(shared(&vm), [disk.clone(), work.clone()]);

    let root = disk_location(&disk).root;
    fixture
        .runtime
        .set_disk_roots(vec![root.clone()])
        .await
        .unwrap();
    assert_eq!(shared(&vm), std::slice::from_ref(&work));
    assert!(fixture.drain_events().iter().any(|event| matches!(
        event,
        InstanceEvent::Warning(text) if text.contains("only once Linux restarts")
    )));

    fixture.runtime.stop(StopMode::Force).await.unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(shared(&vm), [disk, work]);
    assert!(vm.hidden.contains(&root));
}

#[tokio::test]
async fn a_folder_around_a_new_location_goes_while_the_connection_is_down() {
    let fixture = Fixture::new().ready().await;
    let disk = fixture.root.join("disk");
    std::fs::create_dir(&disk).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&disk, false)])
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(shared(&vm), std::slice::from_ref(&disk));

    vm.drop_connections();
    // Time for this end to notice.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let root = disk_location(&disk).root;
    // Whether Linux could be reached again for its mounts is another matter.
    let _ = fixture.runtime.set_disk_roots(vec![root]).await;
    assert!(shared(&vm).is_empty());
}

#[tokio::test]
async fn the_same_locations_again_change_nothing() {
    let fixture = Fixture::new().ready().await;
    let work = fixture.root.join("work");
    std::fs::create_dir(&work).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&work, false)])
        .await
        .unwrap();
    let roots = vec![fixture.root.join("Claude Manager Linux")];
    fixture.runtime.set_disk_roots(roots.clone()).await.unwrap();
    // Applying the shared folders once more would find this one gone.
    std::fs::remove_dir(&work).unwrap();
    fixture.runtime.set_disk_roots(roots).await.unwrap();
    let vm = fixture.hypervisor.last_vm();
    assert_eq!(shared(&vm), [work]);
    fixture.runtime.set_disk_roots(Vec::new()).await.unwrap();
    assert!(shared(&vm).is_empty());
}

#[tokio::test]
async fn a_location_that_is_not_there_is_refused_and_hidden_all_the_same() {
    let away = PathBuf::from("/Volumes/Away/Claude Manager Linux");
    let fixture = Fixture::with(|spec| spec.disk_roots = vec![away.clone()]);
    for path in [away.clone(), away.join("inside")] {
        let folder = Project {
            path,
            ..project(&fixture.root, false)
        };
        let refused = fixture.runtime.set_projects(vec![folder]).await;
        assert!(
            matches!(
                refused,
                Err(InstanceError::InvalidProject {
                    reason: Rejection::Protected,
                    ..
                })
            ),
            "{refused:?}"
        );
    }
    let fixture = fixture.ready().await;
    assert!(fixture.hypervisor.last_vm().hidden.contains(&away));

    // The next boot hides what the list says by then.
    fixture.runtime.stop(StopMode::Force).await.unwrap();
    let elsewhere = PathBuf::from("/Volumes/Elsewhere/Claude Manager Linux");
    fixture
        .runtime
        .set_disk_roots(vec![elsewhere.clone()])
        .await
        .unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    let vm = fixture.hypervisor.last_vm();
    assert!(vm.hidden.contains(&elsewhere));
    assert!(!vm.hidden.contains(&away));
}
