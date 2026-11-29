//! Hardware acceptance on Apple Silicon with the normal helper sandbox.
//!
//! Requires staged QEMU/helper/bridge assets and an installed test base image:
//! `CM_HOME=target/spike/instance CM_VMHELPER=<absolute helper path> cargo test -p cm-vm --test hardware_real -- --ignored --nocapture`.

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used)]

#[path = "hardware_real/fixture.rs"]
mod fixture;
#[path = "hardware_real/network.rs"]
mod network;

use cm_model::{ArmCpuModel, HardwareArch, HardwareEdit, HardwareProfile};
use fixture::Machine;

#[tokio::test]
#[ignore = "boots an isolated Linux VM; see the file header"]
async fn cloud_kernel_device_inventory() {
    let profile =
        HardwareProfile::generate_for(HardwareArch::Aarch64, [0x71; 32], &[], 2048).unwrap();
    let mut machine = Machine::new(profile).await;
    println!("{}", machine.inventory().await);
    machine.check_network().await;
    machine.restart().await;
    machine.check_network().await;
    machine.stop().await;
}

#[tokio::test]
#[ignore = "boots an edited legacy CPU profile without changing its MIDR; see file header"]
async fn editing_a_legacy_cpu_brand_keeps_its_hardware_presentation() {
    let mut profile =
        HardwareProfile::generate_new(HardwareArch::Aarch64, [0x72; 32], &[], 2048).unwrap();
    profile.presentation.as_mut().unwrap().chassis_type = None;
    let before = profile.presentation.clone();
    let profile = profile
        .edited(
            &HardwareEdit {
                cpu_brand: Some("Custom legacy CPU".into()),
                ..HardwareEdit::default()
            },
            [0x73; 32],
        )
        .unwrap();
    assert_eq!(profile.presentation, before);

    let mut machine = Machine::new(profile).await;
    let before = machine.inventory().await;
    verify(&machine.profile, &before);
    machine.check_network().await;
    machine.restart().await;
    let after = machine.inventory().await;
    verify_stable(&before, &after);
    machine.check_network().await;
    machine.stop().await;
    println!(
        "{}",
        serde_json::json!({
            "edited_legacy_cpu": machine.profile.cpu.brand,
            "cpu_part": after["cpu_part"],
            "cpu_names": after["cpu_names"],
            "chassis_type": after["dmi"]["chassis_type"],
        })
    );
}

#[tokio::test]
#[ignore = "boots each supported ARM CPU identity; see the file header"]
async fn every_supported_cpu_identity_boots_the_cloud_kernel() {
    for model in [
        ArmCpuModel::IcestormM1Max,
        ArmCpuModel::FirestormM1Max,
        ArmCpuModel::BlizzardM2,
        ArmCpuModel::AvalancheM2,
        ArmCpuModel::BlizzardM2Max,
        ArmCpuModel::AvalancheM2Max,
    ] {
        let mut profile =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [0x49; 32], &[], 2048).unwrap();
        let preset = match model {
            ArmCpuModel::IcestormM1Max | ArmCpuModel::FirestormM1Max => "apple-mac-studio-m1-max",
            ArmCpuModel::BlizzardM2 | ArmCpuModel::AvalancheM2 => "apple-macbook-air-13-m2",
            ArmCpuModel::BlizzardM2Max | ArmCpuModel::AvalancheM2Max => {
                "apple-macbook-pro-16-m2-max"
            }
        };
        profile = profile
            .edited(
                &HardwareEdit {
                    preset: Some(preset.into()),
                    ..HardwareEdit::default()
                },
                [0x49; 32],
            )
            .unwrap();
        profile.presentation.as_mut().unwrap().arm_cpu = Some(model);
        let mut machine = Machine::new(profile).await;
        verify(&machine.profile, &machine.inventory().await);
        machine.check_network().await;
        println!(
            "CPU identity {} boots and passes network/storage checks",
            model.name()
        );
        machine.stop().await;
    }
}

#[tokio::test]
#[ignore = "boots two isolated Linux VMs and restarts them; see the file header"]
async fn new_machines_present_different_stable_hardware() {
    let first =
        HardwareProfile::generate_new(HardwareArch::Aarch64, [0x19; 32], &[], 2048).unwrap();
    let second = HardwareProfile::generate_new(
        HardwareArch::Aarch64,
        [0x29; 32],
        std::slice::from_ref(&first),
        2048,
    )
    .unwrap();
    let mut a = Machine::new(first).await;
    let a_before = a.inventory().await;
    verify(&a.profile, &a_before);
    a.check_network().await;
    a.stop().await;

    let mut b = Machine::new(second).await;
    let b_before = b.inventory().await;
    verify(&b.profile, &b_before);
    b.check_network().await;
    for field in ["cpu_part", "machine_id"] {
        assert_ne!(a_before[field], b_before[field], "{field}");
    }
    assert_ne!(
        a_before["disks"]["nvme0n1"]["wwid"],
        b_before["disks"]["nvme0n1"]["wwid"]
    );
    assert_eq!(a_before["cpu_features"], b_before["cpu_features"]);
    for field in [
        "product_uuid",
        "product_name",
        "product_serial",
        "board_name",
        "board_serial",
        "bios_version",
    ] {
        assert_ne!(a_before["dmi"][field], b_before["dmi"][field], "{field}");
    }
    let ap = a.profile.presentation.as_ref().unwrap();
    let bp = b.profile.presentation.as_ref().unwrap();
    assert_ne!(ap.nic.pci_id(), bp.nic.pci_id());
    assert_ne!(ap.disk.pci_id(), bp.disk.pci_id());
    assert_ne!(ap.gpu.pci_id(), bp.gpu.pci_id());
    assert_ne!(ap.usb.pci_id(), bp.usb.pci_id());
    println!(
        "{}",
        serde_json::json!({"new_vm_a": a_before, "new_vm_b": b_before})
    );

    b.restart().await;
    verify_stable(&b_before, &b.inventory().await);
    b.check_network().await;
    b.stop().await;
    a.restart().await;
    verify_stable(&a_before, &a.inventory().await);
    a.check_network().await;
    a.stop().await;
}

fn verify(profile: &HardwareProfile, actual: &serde_json::Value) {
    let presentation = profile.presentation.as_ref().unwrap();
    let midr = presentation.arm_cpu.unwrap().midr();
    let part = u64::from_str_radix(
        actual["cpu_part"]
            .as_str()
            .unwrap()
            .trim_start_matches("0x"),
        16,
    )
    .unwrap();
    assert_eq!(part, (midr >> 4) & 0xfff);
    assert_eq!(
        actual["cpu_names"]["Model name:"],
        presentation.arm_cpu.unwrap().name()
    );
    assert_eq!(
        actual["dmi"]["product_uuid"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase(),
        profile.system.uuid.to_string()
    );
    assert_eq!(actual["dmi"]["product_name"], profile.system.product);
    assert_eq!(actual["dmi"]["board_name"], profile.board.product);
    assert_eq!(actual["dmi"]["board_serial"], profile.board.serial);
    assert_eq!(actual["dmi"]["bios_version"], profile.bios.version);
    if presentation.chassis_type.is_some() {
        assert_eq!(
            actual["dmi"]["chassis_type"],
            profile.chassis.kind.to_string()
        );
    }
    for id in [
        presentation.nic.pci_id(),
        presentation.disk.pci_id(),
        presentation.gpu.pci_id(),
        presentation.usb.pci_id(),
    ] {
        let id = format!("0x{:04x}:0x{:04x}", id.0, id.1);
        assert!(
            actual["pci"]
                .as_array()
                .unwrap()
                .iter()
                .any(|device| device["id"] == id),
            "missing {id}: {actual}"
        );
    }
    let disk = &profile.disks[0];
    let serial: String = disk.serial.chars().take(20).collect();
    let found = actual["disks"]
        .as_object()
        .unwrap()
        .values()
        .find(|value| value["serial"] == serial)
        .unwrap();
    assert_eq!(
        found["model"],
        disk.model.chars().take(40).collect::<String>()
    );
    assert_eq!(
        found["firmware_rev"],
        disk.firmware.chars().take(8).collect::<String>()
    );
    let wwid = found["wwid"].as_str().unwrap().to_ascii_lowercase();
    let hex = |value: &str| {
        value
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let fallback = format!(
        "nvme.{:04x}-{}-{}-00000001",
        presentation.disk.pci_id().0,
        hex(&serial),
        hex(&disk.model.chars().take(40).collect::<String>())
    );
    assert!(
        wwid == format!("eui.{}", disk.wwn.to_ascii_lowercase()) || wwid == fallback,
        "{found}"
    );
}

fn verify_stable(before: &serde_json::Value, after: &serde_json::Value) {
    for field in [
        "cpu_part",
        "cpu_features",
        "machine_id",
        "dmi",
        "disks",
        "pci",
    ] {
        assert_eq!(
            before[field], after[field],
            "changed after restart: {field}"
        );
    }
}
