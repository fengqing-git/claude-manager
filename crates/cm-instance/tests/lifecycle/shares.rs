//! Shared folders: validation, live changes, read-only, conversation sharing,
//! and withdrawing folders that are no longer (or no longer safely) shared.

use cm_instance::{
    ConversationMount, InstanceError, InstanceEvent, MountProblemKind, SessionSharing,
};
use cm_vm::ShareKey;

use crate::fixture::{Fixture, project};

#[tokio::test]
async fn projects_are_validated_then_shared_live() {
    let fixture = Fixture::ready(Fixture::new()).await;
    // Inside Linux it would cover Linux's own /usr.
    let system = project(std::path::Path::new("/usr"), false);
    let rejected = fixture.runtime.set_projects(vec![system]).await;
    assert!(
        matches!(rejected, Err(InstanceError::InvalidProject { .. })),
        "{rejected:?}"
    );

    let folder = fixture.root.join("my project 專案");
    std::fs::create_dir(&folder).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&folder, false)])
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    let shared = vm.share_sets.lock().unwrap().last().unwrap().clone();
    let (key, dir) = shared.0.iter().next().unwrap();
    assert!(key.as_str().starts_with("p-"));
    assert_eq!(dir.host_path, folder);
    let target = cm_guest::quote(folder.to_str().unwrap());
    assert!(
        vm.os
            .lock()
            .unwrap()
            .count(&format!("cm_bind '{key}' {target} rw"))
            >= 1
    );

    fixture.runtime.set_projects(Vec::new()).await.unwrap();
    assert!(vm.share_sets.lock().unwrap().last().unwrap().0.is_empty());
}

#[tokio::test]
async fn session_sharing_switches_between_the_pool_and_the_mac() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let vm = fixture.hypervisor.last_vm();
    let last_keys = || -> Vec<String> {
        let sets = vm.share_sets.lock().unwrap();
        sets.last()
            .unwrap()
            .0
            .keys()
            .map(|key| key.as_str().to_owned())
            .collect()
    };
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Instances)
        .await
        .unwrap();
    assert_eq!(last_keys(), ["sessions"]);
    let pool = vm.share_sets.lock().unwrap().last().unwrap().0[&ShareKey::new("sessions").unwrap()]
        .host_path
        .clone();
    assert_eq!(pool, fixture.root.join("conversations"));
    assert!(
        vm.os.lock().unwrap().count(&format!(
            "find '{}/.claude/projects' -mindepth 1 -maxdepth 1 -exec cp -an",
            fixture.guest_home()
        )) >= 1
    );

    fixture
        .runtime
        .set_session_sharing(SessionSharing::WithMac)
        .await
        .unwrap();
    assert_eq!(last_keys(), ["sessions-mac"]);
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Off)
        .await
        .unwrap();
    assert!(last_keys().is_empty());
}

#[tokio::test]
async fn the_conversation_view_says_whether_it_is_mounted_and_why_not() {
    let fixture = Fixture::new();
    assert_eq!(fixture.runtime.conversation_status().await, None);
    let fixture = Fixture::ready(fixture).await;
    let id = fixture.runtime.id();
    let status = fixture.runtime.conversation_status().await.unwrap();
    assert_eq!(status.mount, ConversationMount::Off);

    let folder = fixture.root.join("app");
    std::fs::create_dir(&folder).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&folder, false)])
        .await
        .unwrap();
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Conversations(id))
        .await
        .unwrap();
    let status = fixture.runtime.conversation_status().await.unwrap();
    let ConversationMount::Mounted(layout) = status.mount else {
        panic!("the view is mounted: {status:?}");
    };
    let library = fixture.root.join("mac-home/.claude/projects");
    assert_eq!(layout.library, library);
    assert_eq!(
        layout.private,
        fixture
            .root
            .join("instances")
            .join(id.to_string())
            .join("conversations")
    );
    assert_eq!(layout.rules.folders.len(), 1);
    assert_eq!(status.migration, None, "the fake Linux keeps no report");

    // The file server will not offer it.
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Off)
        .await
        .unwrap();
    let refuses = &fixture.hypervisor.last_vm().refuses_shares;
    refuses.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(
        fixture
            .runtime
            .set_session_sharing(SessionSharing::Conversations(id))
            .await
            .is_err()
    );
    refuses.store(false, std::sync::atomic::Ordering::SeqCst);
    let status = fixture.runtime.conversation_status().await.unwrap();
    let ConversationMount::Failed(problem) = status.mount else {
        panic!("the view is not mounted: {status:?}");
    };
    assert_eq!(problem.kind, MountProblemKind::NotMounted);
    assert!(!problem.detail.is_empty());

    // This computer's conversation folder replaced by a file: the account keeps its own.
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Off)
        .await
        .unwrap();
    std::fs::remove_dir_all(&library).unwrap();
    std::fs::write(&library, "").unwrap();
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Conversations(id))
        .await
        .unwrap();
    let status = fixture.runtime.conversation_status().await.unwrap();
    let ConversationMount::Failed(problem) = status.mount else {
        panic!("the view is not mounted: {status:?}");
    };
    assert_eq!(problem.kind, MountProblemKind::FolderUnavailable);
    assert!(problem.detail.contains("cannot be opened"), "{problem:?}");
}

#[tokio::test]
async fn a_folder_renamed_on_the_mac_does_not_block_new_shares() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let old = fixture.root.join("old name");
    std::fs::create_dir(&old).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&old, false)])
        .await
        .unwrap();
    let new = fixture.root.join("new name");
    std::fs::rename(&old, &new).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&new, false)])
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    let shared = vm.share_sets.lock().unwrap().last().unwrap().clone();
    let paths: Vec<_> = shared.0.values().map(|dir| dir.host_path.clone()).collect();
    assert_eq!(paths, [new]);
}

#[tokio::test]
async fn overlapping_projects_are_refused_as_a_whole() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let outer = fixture.root.join("work");
    let inner = outer.join("app");
    let sibling = fixture.root.join("work2");
    for folder in [&inner, &sibling] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let project = |path: &std::path::Path| project(path, false);
    fixture
        .runtime
        .set_projects(vec![project(&outer), project(&sibling)])
        .await
        .unwrap();
    for projects in [
        vec![project(&outer), project(&inner)],
        vec![project(&inner), project(&outer)],
        vec![project(&sibling), project(&sibling)],
    ] {
        let refused = fixture.runtime.set_projects(projects.clone()).await;
        assert!(
            matches!(
                refused,
                Err(InstanceError::InvalidProject {
                    reason: cm_instance::Rejection::Overlaps(_),
                    ..
                })
            ),
            "{projects:?}: {refused:?}"
        );
    }
    // The last accepted set is still the one shared.
    let vm = fixture.hypervisor.last_vm();
    let shared = vm.share_sets.lock().unwrap().last().unwrap().clone();
    let mut paths: Vec<_> = shared.0.values().map(|dir| dir.host_path.clone()).collect();
    paths.sort();
    assert_eq!(paths, [outer, sibling]);
}

#[tokio::test]
async fn changing_writability_replaces_the_share_and_rebinds_read_only() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let folder = fixture.root.join("shared by two accounts");
    std::fs::create_dir(&folder).unwrap();
    let vm = fixture.hypervisor.last_vm();
    let last_share = || {
        let sets = vm.share_sets.lock().unwrap();
        let set = sets.last().unwrap();
        assert_eq!(set.0.len(), 1, "{set:?}");
        let (key, dir) = set.0.iter().next().unwrap();
        (key.as_str().to_owned(), dir.read_only)
    };
    let target = cm_guest::quote(folder.to_str().unwrap());

    fixture
        .runtime
        .set_projects(vec![project(&folder, false)])
        .await
        .unwrap();
    let (writable_key, is_read_only) = last_share();
    assert!(!is_read_only);

    fixture
        .runtime
        .set_projects(vec![project(&folder, true)])
        .await
        .unwrap();
    let (read_only_key, is_read_only) = last_share();
    assert!(is_read_only, "the VM's share itself is read-only");
    assert_ne!(
        read_only_key, writable_key,
        "a new share object, not the old one"
    );
    let binds = vm
        .os
        .lock()
        .unwrap()
        .count(&format!("cm_bind '{read_only_key}' {target} ro"));
    assert!(binds >= 1);

    fixture
        .runtime
        .set_projects(vec![project(&folder, false)])
        .await
        .unwrap();
    assert_eq!(last_share(), (writable_key.clone(), false));
    assert!(
        vm.os
            .lock()
            .unwrap()
            .count(&format!("cm_bind '{writable_key}' {target} rw"))
            >= 2
    );
}

#[tokio::test]
async fn a_folder_swapped_for_a_link_is_refused_and_withdrawn() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let folder = fixture.root.join("app");
    let elsewhere = fixture.root.join("elsewhere");
    std::fs::create_dir(&folder).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    let chosen = project(&folder, false);
    fixture
        .runtime
        .set_projects(vec![chosen.clone()])
        .await
        .unwrap();
    std::fs::remove_dir(&folder).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();

    let refused = fixture.runtime.set_projects(vec![chosen.clone()]).await;
    assert!(
        matches!(
            refused,
            Err(InstanceError::InvalidProject {
                reason: cm_instance::Rejection::Changed,
                ..
            })
        ),
        "{refused:?}"
    );
    // Any later apply of the (unchanged) settings withdraws it from the VM.
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Off)
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    assert!(vm.share_sets.lock().unwrap().last().unwrap().0.is_empty());

    // Another folder under the same name is not the one chosen either.
    std::fs::remove_file(&folder).unwrap();
    std::fs::create_dir(&folder).unwrap();
    assert!(matches!(
        fixture.runtime.set_projects(vec![chosen]).await,
        Err(InstanceError::InvalidProject {
            reason: cm_instance::Rejection::Replaced,
            ..
        })
    ));
}

/// A folder that is gone when the shares are applied (a disk that mounts after Linux started)
/// reaches the running Linux once it is back, without a restart or a change of settings.
#[tokio::test]
async fn a_folder_missing_when_the_shares_were_applied_comes_back_by_itself() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let disk = fixture.root.join("disk");
    let kept = fixture.root.join("kept");
    std::fs::create_dir(&disk).unwrap();
    std::fs::create_dir(&kept).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&disk, false), project(&kept, false)])
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    let bind = format!("cm_bind '{}'", shared_key(&vm, &disk));
    let binds = || vm.os.lock().unwrap().count(&bind);
    let bound_before = binds();
    let away = fixture.root.join("not mounted");
    std::fs::rename(&disk, &away).unwrap();
    // Any update of the shares leaves it out now, as a boot would.
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Instances)
        .await
        .unwrap();
    let shared = || -> Vec<std::path::PathBuf> {
        let sets = vm.share_sets.lock().unwrap();
        let last = sets.last().unwrap();
        last.0.values().map(|dir| dir.host_path.clone()).collect()
    };
    assert!(!shared().contains(&disk), "{:?}", shared());
    assert!(shared().contains(&kept), "{:?}", shared());

    std::fs::rename(&away, &disk).unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
    while !shared().contains(&disk) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the folder never came back: {:?}",
            shared()
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // The share comes back before Linux binds it.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while binds() <= bound_before {
        assert!(
            tokio::time::Instant::now() < deadline,
            "Linux never bound it again"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

fn shared_key(vm: &cm_instance::testing::FakeVm, folder: &std::path::Path) -> String {
    let sets = vm.share_sets.lock().unwrap();
    let (key, _) = sets
        .last()
        .unwrap()
        .0
        .iter()
        .find(|(_, dir)| dir.host_path == folder)
        .unwrap();
    key.as_str().to_owned()
}

#[tokio::test]
async fn a_removal_happens_even_when_a_kept_folder_vanished() {
    let fixture = Fixture::ready(Fixture::new()).await;
    let vanished = fixture.root.join("vanished");
    let kept = fixture.root.join("kept");
    std::fs::create_dir(&vanished).unwrap();
    std::fs::create_dir(&kept).unwrap();
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Instances)
        .await
        .unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&vanished, false), project(&kept, false)])
        .await
        .unwrap();
    // Renamed on the Mac behind our back: the helper now refuses any set naming it.
    std::fs::rename(&vanished, fixture.root.join("renamed")).unwrap();
    // Withdrawing the conversation pool must still work, and drops the vanished folder too.
    fixture
        .runtime
        .set_session_sharing(SessionSharing::Off)
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    let sets = vm.share_sets.lock().unwrap();
    let paths: Vec<_> = sets
        .last()
        .unwrap()
        .0
        .values()
        .map(|dir| dir.host_path.clone())
        .collect();
    assert_eq!(paths, [kept]);
    assert!(!vm.killed.load(std::sync::atomic::Ordering::SeqCst));
}

#[tokio::test]
async fn a_helper_that_cannot_withdraw_a_folder_takes_the_vm_down() {
    let mut fixture = Fixture::ready(Fixture::new()).await;
    let folder = fixture.root.join("secret project");
    std::fs::create_dir(&folder).unwrap();
    fixture
        .runtime
        .set_projects(vec![project(&folder, false)])
        .await
        .unwrap();
    let vm = fixture.hypervisor.last_vm();
    vm.refuses_shares
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(fixture.runtime.set_projects(Vec::new()).await.is_err());
    assert!(vm.killed.load(std::sync::atomic::Ordering::SeqCst));
    fixture.wait_for(|state| !state.is_ready()).await;
    assert!(fixture.drain_events().iter().any(|event| matches!(
        event,
        InstanceEvent::Warning(text) if text.contains("could not be withdrawn")
    )));
}

#[tokio::test]
async fn folders_the_daemon_protects_are_never_shared() {
    let fixture = Fixture::with(|spec| {
        spec.protected_paths = vec![std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))];
    });
    let fixture = fixture.ready().await;
    let folder = fixture.root.join("inside the protected folder");
    std::fs::create_dir(&folder).unwrap();
    assert!(matches!(
        fixture
            .runtime
            .set_projects(vec![project(&folder, false)])
            .await,
        Err(InstanceError::InvalidProject {
            reason: cm_instance::Rejection::Protected,
            ..
        })
    ));
}
