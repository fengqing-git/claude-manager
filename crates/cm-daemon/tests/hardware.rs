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
async fn an_edit_sticks_and_survives_a_daemon_restart() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Edited", None).await.instance;
    let edited = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: created.id,
            patch: InstancePatch {
                hardware: Some(Box::new(HardwareEdit {
                    board_asset_tag: Some("CM-ASSET-0001".into()),
                    system_sku: Some("EDITED-SKU".into()),
                    ..HardwareEdit::default()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(edited.hardware.board.asset_tag, "CM-ASSET-0001");
    assert_eq!(edited.hardware.system.sku, "EDITED-SKU");
    assert_eq!(
        edited.hardware.system.serial,
        created.hardware.system.serial
    );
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
    assert_eq!(read.hardware, edited.hardware);
    assert_eq!(read.hardware.presentation, created.hardware.presentation);
}

#[tokio::test]
async fn the_model_serials_and_uuids_can_be_repeated_but_not_changed() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Fixed", None).await.instance;
    let presets = client.call::<method::HardwarePresets>(()).await.unwrap();
    let other = presets
        .iter()
        .find(|preset| preset.id != created.hardware.preset)
        .expect("the catalog holds more than one machine");
    let text = || Some("OTHER-1".to_owned());
    let uuid = || Some("2b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d".to_owned());
    let none = HardwareEdit::default;

    for edit in [
        HardwareEdit {
            preset: Some(other.id.clone()),
            ..none()
        },
        HardwareEdit {
            board_serial: text(),
            ..none()
        },
        HardwareEdit {
            system_serial: text(),
            ..none()
        },
        HardwareEdit {
            system_uuid: uuid(),
            ..none()
        },
        HardwareEdit {
            chassis_serial: text(),
            ..none()
        },
        HardwareEdit {
            disk_serial: text(),
            ..none()
        },
        HardwareEdit {
            gpu_serial: text(),
            ..none()
        },
        HardwareEdit {
            gpu_uuid: uuid(),
            ..none()
        },
    ] {
        let refused = client
            .call::<method::InstanceUpdate>(UpdateInstance {
                id: created.id,
                patch: InstancePatch {
                    name: Some("Renamed".into()),
                    hardware: Some(Box::new(edit.clone())),
                    ..InstancePatch::default()
                },
            })
            .await;
        let error = refused.expect_err("the daemon refuses the change");
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{edit:?}");
    }

    // An older client's request that repeats the current values is still saved.
    let machine = &created.hardware;
    let saved = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: created.id,
            patch: InstancePatch {
                hardware: Some(Box::new(HardwareEdit {
                    preset: Some(machine.preset.clone()),
                    board_serial: Some(machine.board.serial.clone()),
                    system_serial: Some(machine.system.serial.clone()),
                    system_uuid: Some(machine.system.uuid.to_string()),
                    chassis_serial: Some(machine.chassis.serial.clone()),
                    disk_serial: Some(machine.disks[0].serial.clone()),
                    gpu_serial: Some(machine.gpu.serial.clone()),
                    gpu_uuid: Some(machine.gpu.uuid.to_string()),
                    ..none()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
        .instance;
    assert_eq!(saved.hardware, created.hardware);
    assert_eq!(saved.name, created.name);
}

#[tokio::test]
async fn an_older_client_asking_for_new_serials_gets_the_same_machine() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Older", None).await.instance;
    let decoded = method::Call::decode(
        "instance.update",
        serde_json::json!({"id": created.id, "patch": {"hardware": {"reseed": true}}}),
    )
    .unwrap();
    let method::Call::InstanceUpdate(request) = decoded else {
        panic!("decoded another method");
    };

    let updated = client
        .call::<method::InstanceUpdate>(request)
        .await
        .unwrap()
        .instance;

    assert_eq!(updated.hardware, created.hardware);
}

#[tokio::test]
async fn a_value_that_could_break_the_command_line_is_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = create_instance(&client, "Refused", None).await.instance;
    for edit in [
        HardwareEdit {
            system_sku: Some("bad\u{7}sku".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            disk_wwn: Some("not-a-wwn".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            bios_release_date: Some("13.09.2024".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            cpu_brand: Some("Example CPU, 3.2GHz".into()),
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
async fn a_running_account_gets_edited_hardware_at_its_next_start() {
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
                    board_asset_tag: Some("NEW-ASSET-1".into()),
                    ..HardwareEdit::default()
                })),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(edited.instance.hardware.board.asset_tag, "NEW-ASSET-1");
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
