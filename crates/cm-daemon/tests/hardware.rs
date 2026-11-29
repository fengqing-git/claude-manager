#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::{HardwareArch, HardwareEdit};
use cm_proto::method;
use cm_proto::{ErrorCode, InstancePatch, InstanceTarget, StartInstance, UpdateInstance};
use common::{TestDaemon, create_instance, eventually, fast_timing};

#[tokio::test]
async fn concurrent_new_accounts_get_different_real_machines() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let (first, second) = tokio::join!(
        create_instance(&client, "Work", None),
        create_instance(&client, "Personal", None),
    );
    let first = first.instance;
    let second = second.instance;

    assert_eq!(first.hardware.arch, HardwareArch::host());
    assert_eq!(second.hardware.arch, HardwareArch::host());
    assert_ne!(first.hardware.preset, second.hardware.preset);
    assert_ne!(first.hardware.system.uuid, second.hardware.system.uuid);
    assert_ne!(first.hardware.nic.mac, second.hardware.nic.mac);
    let first_devices = first.hardware.presentation.as_ref().unwrap();
    let second_devices = second.hardware.presentation.as_ref().unwrap();
    if HardwareArch::host() == HardwareArch::Aarch64 {
        assert_ne!(first_devices.arm_cpu, second_devices.arm_cpu);
    }
    assert_ne!(first_devices.nic, second_devices.nic);
    assert_ne!(first_devices.disk, second_devices.disk);
    assert_ne!(first_devices.gpu, second_devices.gpu);
    assert_ne!(first_devices.usb, second_devices.usb);
    assert_eq!(first.hardware.version, cm_model::HardwareProfile::VERSION);
    first.hardware.validate().unwrap();

    let presets = client.call::<method::HardwarePresets>(()).await.unwrap();
    assert!(
        presets
            .iter()
            .any(|preset| preset.id == first.hardware.preset)
    );
    assert!(
        presets
            .iter()
            .any(|preset| preset.id == second.hardware.preset)
    );
    assert!(
        presets
            .iter()
            .all(|preset| preset.arch == HardwareArch::host())
    );
}

#[tokio::test]
async fn an_edited_serial_sticks_and_survives_a_daemon_restart() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Serial", None).await.instance;
    let edited = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: created.id,
            patch: InstancePatch {
                hardware: Some(Box::new(HardwareEdit {
                    system_serial: Some("CM-EDITED-0001".into()),
                    system_sku: Some("EDITED-SKU".into()),
                    ..HardwareEdit::default()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(edited.hardware.system.serial, "CM-EDITED-0001");
    assert_eq!(edited.hardware.system.sku, "EDITED-SKU");
    assert_eq!(edited.hardware.preset, created.hardware.preset);
    assert_eq!(edited.hardware.nic.mac, created.hardware.nic.mac);

    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    let read = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: created.id.to_string(),
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(read.hardware.system.serial, "CM-EDITED-0001");
    assert_eq!(read.hardware.system.sku, "EDITED-SKU");
    assert_eq!(read.hardware.presentation, created.hardware.presentation);
}

#[tokio::test]
async fn switching_the_model_regenerates_serials_but_keeps_the_address() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Model", None).await.instance;
    let presets = client.call::<method::HardwarePresets>(()).await.unwrap();
    let other = presets
        .iter()
        .find(|preset| preset.id != created.hardware.preset && preset.memory.contains("DDR5"))
        .expect("the catalog holds more than one machine");

    let switched = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: created.id,
            patch: InstancePatch {
                hardware: Some(Box::new(HardwareEdit {
                    preset: Some(other.id.clone()),
                    ..HardwareEdit::default()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;

    assert_eq!(switched.hardware.preset, other.id);
    assert_eq!(switched.hardware.preset_label, other.label);
    assert_ne!(switched.hardware.system.uuid, created.hardware.system.uuid);
    assert_ne!(
        switched.hardware.system.serial,
        created.hardware.system.serial
    );
    assert_eq!(switched.hardware.nic.mac, created.hardware.nic.mac);
    assert_eq!(
        switched.hardware.presentation,
        created.hardware.presentation
    );
    assert!(switched.hardware.memory_summary.contains("4 GB"));
    assert!(switched.hardware.memory.is_empty());
    switched.hardware.validate().unwrap();
}

#[tokio::test]
async fn reseeding_keeps_memory_consistent_with_the_account_allocation() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Memory", None).await.instance;
    let edited = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: created.id,
            patch: InstancePatch {
                hardware: Some(Box::new(HardwareEdit {
                    reseed: Some(true),
                    ..HardwareEdit::default()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;

    assert!(edited.hardware.memory_summary.contains("4 GB"));
    assert_eq!(edited.hardware.presentation, created.hardware.presentation);
    assert!(
        edited
            .hardware
            .memory
            .iter()
            .all(|module| module.size_mib <= edited.resources.memory_mib)
    );
}

#[tokio::test]
async fn a_value_that_could_break_the_command_line_is_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Refused", None).await.instance;
    for edit in [
        HardwareEdit {
            system_serial: Some("bad\u{7}serial".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            system_uuid: Some("not-a-uuid".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            bios_release_date: Some("13.09.2024".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            preset: Some("not-a-machine".into()),
            ..HardwareEdit::default()
        },
    ] {
        let refused = client
            .call::<method::InstanceUpdate>(UpdateInstance {
                id: created.id,
                patch: InstancePatch {
                    hardware: Some(Box::new(edit.clone())),
                    ..InstancePatch::default()
                },
            })
            .await;
        let error = refused.expect_err("the daemon refuses the edit");
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{edit:?}");
    }
    let unchanged = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: created.id.to_string(),
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(unchanged.hardware, created.hardware);
}

#[tokio::test]
async fn a_running_account_gets_the_new_machine_at_its_next_start() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = common::ready_instance(&client, "Pending").await;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: view.instance.id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    let edited = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: view.instance.id,
            patch: InstancePatch {
                hardware: Some(Box::new(HardwareEdit {
                    board_serial: Some("NEW-BOARD-1".into()),
                    ..HardwareEdit::default()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(edited.instance.hardware.board.serial, "NEW-BOARD-1");
    eventually(|| async {
        let status = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: view.instance.id.to_string(),
            })
            .await
            .unwrap()
            .status;
        status.pending_restart
    })
    .await;
}
