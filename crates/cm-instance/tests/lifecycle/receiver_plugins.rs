//! Receiver plugins through the runtime: what reaches the helper in Linux, and how.

use bytes::Bytes;
use cm_instance::{
    InstallOutcome, InstanceError, InstanceState, PluginPackage, PluginState, RemoveOutcome,
    StopMode,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::fixture::Fixture;

fn package(id: Uuid, name: &str, zip: &'static [u8]) -> PluginPackage {
    let sha256 = Sha256::digest(zip)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    PluginPackage {
        id,
        name: name.to_owned(),
        sha256,
        zip: Bytes::from_static(zip),
    }
}

#[tokio::test]
async fn plugins_are_installed_listed_and_removed_as_root_while_linux_runs() {
    let fixture = Fixture::new();
    fixture.hypervisor.os.lock().unwrap().provisioned = true;
    let fixture = fixture.created().await;
    let id = Uuid::new_v4();
    let first = package(id, "cm-report", b"PK first");

    // A stopped account stays stopped.
    assert!(matches!(
        fixture.runtime.install_receiver_plugin(&first).await,
        Err(InstanceError::NotRunning)
    ));
    assert!(matches!(
        fixture.runtime.receiver_plugins().await,
        Err(InstanceError::NotRunning)
    ));
    assert!(matches!(fixture.state(), InstanceState::Stopped(_)));
    assert!(fixture.hypervisor.os.lock().unwrap().commands.is_empty());

    fixture.runtime.ensure_ready().await.unwrap();
    assert_eq!(fixture.runtime.receiver_plugins().await.unwrap(), []);
    assert_eq!(
        fixture
            .runtime
            .install_receiver_plugin(&first)
            .await
            .unwrap(),
        InstallOutcome::Installed
    );
    // The same package again runs nothing.
    assert_eq!(
        fixture
            .runtime
            .install_receiver_plugin(&first)
            .await
            .unwrap(),
        InstallOutcome::Installed
    );
    {
        let os = fixture.hypervisor.os.lock().unwrap();
        // The fake guest fails the helper unless it arrives under sudo.
        let command = os.commands.last().unwrap();
        assert!(command.starts_with("sudo -n sh -c "), "{command}");
        assert_eq!(os.plugin_runs("install"), 2);
        assert_eq!(
            os.plugin_scripts,
            [format!("install.sh cm-report {}", first.sha256)]
        );
    }
    let listed = fixture.runtime.receiver_plugins().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(listed[0].state, PluginState::Installed);
    assert_eq!(listed[0].sha256, first.sha256);

    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .plugin_install_failures = 1;
    let second = package(id, "cm-report", b"PK second");
    assert_eq!(
        fixture
            .runtime
            .install_receiver_plugin(&second)
            .await
            .unwrap(),
        InstallOutcome::Failed {
            exit_code: Some(1),
            output: "install.sh: failed\n".into()
        }
    );
    let listed = fixture.runtime.receiver_plugins().await.unwrap();
    assert_eq!(listed[0].state, PluginState::Failed);

    // Refused here, before Linux hears of it.
    let runs = fixture.hypervisor.os.lock().unwrap().scripts.len();
    let mut tampered = second.clone();
    tampered.zip = Bytes::from_static(b"PK tampered");
    assert!(matches!(
        fixture.runtime.install_receiver_plugin(&tampered).await,
        Err(InstanceError::InvalidPlugin("sha256 mismatch"))
    ));
    let mut renamed = second.clone();
    renamed.name = "../etc".into();
    assert!(matches!(
        fixture.runtime.install_receiver_plugin(&renamed).await,
        Err(InstanceError::InvalidPlugin("name"))
    ));
    assert_eq!(fixture.hypervisor.os.lock().unwrap().scripts.len(), runs);

    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .plugin_uninstall_failures = 1;
    assert_eq!(
        fixture.runtime.remove_receiver_plugin(id).await.unwrap(),
        RemoveOutcome::UninstallFailed {
            exit_code: Some(1),
            output: "uninstall.sh: failed\n".into()
        }
    );
    assert_eq!(fixture.runtime.receiver_plugins().await.unwrap(), []);
    assert_eq!(
        fixture.runtime.remove_receiver_plugin(id).await.unwrap(),
        RemoveOutcome::Removed
    );
    assert_eq!(fixture.runtime.activity().borrow().holds, 0);

    fixture.runtime.stop(StopMode::Force).await.unwrap();
    assert!(matches!(
        fixture.runtime.remove_receiver_plugin(id).await,
        Err(InstanceError::NotRunning)
    ));
}
