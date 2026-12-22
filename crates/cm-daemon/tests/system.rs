//! `system.diskUsage` and `system.reset`: what the app's data takes on disk, and removing all
//! of it while leaving everything outside the app's data folder alone.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cm_model::{LanguagePreference, ProxyCredentials};
use cm_platform::SecretStore;
use cm_proto::method;
use cm_proto::{
    AddFolder, ErrorCode, Event, InstallShortcuts, NewProxy, PreferencesPatch, RESET_CONFIRMATION,
    ResetParams, StartInstance,
};
use common::disks::{self, Disk};
use common::{TestDaemon, create_instance, next_event, project_dir};

const DEV_BIN: &str = ".local/share/dev.zoe.claude-manager.dev/bin";

/// Everything below `root`: each file's contents, each link's target, and each folder.
fn tree(root: &Path) -> BTreeMap<PathBuf, String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let kind = fs::symlink_metadata(&path).unwrap().file_type();
            let what = if kind.is_symlink() {
                format!("link to {}", fs::read_link(&path).unwrap().display())
            } else if kind.is_dir() {
                folders.push(path.clone());
                "folder".to_owned()
            } else {
                format!(
                    "file {}",
                    String::from_utf8_lossy(&fs::read(&path).unwrap())
                )
            };
            found.insert(path.strip_prefix(root).unwrap().to_owned(), what);
        }
    }
    found
}

#[tokio::test]
async fn disk_usage_has_an_entry_for_every_account_in_order() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let one = create_instance(&client, "One", None).await.instance.id;
    let two = create_instance(&client, "Two", None).await.instance.id;
    fs::write(
        daemon.paths.instance_dir(two).join("disk.img"),
        vec![7_u8; 256 * 1024],
    )
    .unwrap();

    let usage = client.call::<method::SystemDiskUsage>(()).await.unwrap();
    assert!(!usage.is_partial);
    let accounts: Vec<_> = usage.accounts.iter().map(|entry| entry.instance).collect();
    assert_eq!(accounts, [one, two]);
    assert!(usage.accounts[1].linux >= 256 * 1024, "{usage:?}");
    assert!(usage.other > 0, "the settings database counts: {usage:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn disk_usage_counts_an_account_on_another_disk_and_says_when_that_is_away() {
    let disk = Disk::new();
    let (daemon, client, work) = disks::with_work_on(&disk).await;
    let trashed = disk.folder().join(".trash/old");
    for (folder, kibibytes) in [(disk.account(work), 256), (trashed, 128)] {
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("disk.img"), vec![7_u8; kibibytes * 1024]).unwrap();
    }

    let usage = client.call::<method::SystemDiskUsage>(()).await.unwrap();
    assert!(!usage.is_partial, "{usage:?}");
    assert!(usage.accounts[0].linux >= 256 * 1024, "{usage:?}");
    assert!(usage.trash >= 128 * 1024, "{usage:?}");

    disk.disconnect();
    let usage = client.call::<method::SystemDiskUsage>(()).await.unwrap();
    assert!(usage.is_partial, "{usage:?}");
    assert!(usage.accounts[0].linux < 256 * 1024, "{usage:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn reset_removes_every_setting_and_touches_nothing_else() {
    let daemon = TestDaemon::start().await;
    let home = daemon.home();
    fs::write(home.join(".zshrc"), "export B=2\n").unwrap();
    fs::write(home.join("notes.txt"), "keep me").unwrap();
    let client = daemon.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "tokyo".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            link: None,
            credentials: Some(ProxyCredentials {
                username: "user".into(),
                password: "s3cret-7319".into(),
            }),
            front: None,
        })
        .await
        .unwrap();
    let one = create_instance(&client, "One", Some(proxy.id))
        .await
        .instance
        .id;
    let two = create_instance(&client, "Two", Some(proxy.id))
        .await
        .instance
        .id;
    client
        .call::<method::ShortcutsInstall>(InstallShortcuts {
            dir: None,
            add_to_path: true,
        })
        .await
        .unwrap();
    // Another tool's program in the same folder as the commands.
    fs::write(home.join(DEV_BIN).join("other-tool"), "#!/bin/sh\n").unwrap();
    let project = project_dir();
    fs::write(project.path().join("main.rs"), "fn main() {}\n").unwrap();
    let folder = client
        .call::<method::FolderAdd>(AddFolder {
            path: project.path().to_str().unwrap().into(),
            instances: vec!["One".into(), "Two".into()],
            replace: false,
        })
        .await
        .unwrap();
    client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::ZhTw),
            onboarding_done: Some(true),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "One".into(),
            wait: true,
        })
        .await
        .unwrap();
    let component = daemon.paths.components_dir().join("linux/keep.txt");
    fs::create_dir_all(component.parent().unwrap()).unwrap();
    fs::write(&component, "downloaded").unwrap();
    fs::write(
        daemon.paths.conversations_dir().join("session.jsonl"),
        "{}\n",
    )
    .unwrap();
    assert!(home.join(DEV_BIN).join("claude2").exists());
    let home_before = tree(&home);
    let project_before = tree(project.path());

    let refused = client
        .call::<method::SystemReset>(ResetParams {
            confirm: "reset".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConfirmationMismatch);
    assert_eq!(refused.param("expected"), Some(RESET_CONFIRMATION));
    assert_eq!(
        client.call::<method::InstanceList>(()).await.unwrap().len(),
        2,
        "a wrong phrase changes nothing"
    );

    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();

    assert!(
        client
            .call::<method::InstanceList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        client
            .call::<method::FolderList>(())
            .await
            .unwrap()
            .is_empty()
    );
    let preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(preferences.language, LanguagePreference::System);
    assert!(!preferences.onboarding_done);
    assert!(preferences.shortcuts.is_some(), "`cm` stays installed");
    assert!(
        daemon
            .secrets
            .proxy_credentials(proxy.id)
            .unwrap()
            .is_none()
    );
    for id in [one, two] {
        next_event(
            &mut events,
            |event| matches!(event, Event::InstanceRemoved(removed) if removed.id == id),
        )
        .await;
        assert!(!daemon.paths.instance_dir(id).exists());
    }
    next_event(
        &mut events,
        |event| matches!(event, Event::ProxyRemoved(removed) if removed.id == proxy.id),
    )
    .await;
    next_event(
        &mut events,
        |event| matches!(event, Event::FolderRemoved(removed) if removed.id == folder.id),
    )
    .await;
    next_event(&mut events, |event| matches!(event, Event::PrefsChanged(_))).await;

    // Downloads stay; the pooled conversations went with the accounts.
    assert_eq!(fs::read_to_string(&component).unwrap(), "downloaded");
    assert!(
        fs::read_dir(daemon.paths.conversations_dir())
            .unwrap()
            .next()
            .is_none()
    );
    // Outside the data folder, only the accounts' own commands are gone.
    let mut expected = home_before;
    for command in ["claude1", "claude2"] {
        assert!(expected.remove(&Path::new(DEV_BIN).join(command)).is_some());
    }
    assert_eq!(tree(&home), expected);
    assert_eq!(tree(project.path()), project_before);

    // Slots are still never handed out twice.
    let three = create_instance(&client, "Three", None).await;
    assert_eq!(three.instance.slot.get(), 3);
    daemon.stop().await;
}
