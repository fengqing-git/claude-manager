#![allow(clippy::unwrap_used)] // Fixtures must fail the test immediately.

use super::catalog;
use super::*;

fn ids(arch: HardwareArch) -> Vec<String> {
    preset_summaries(arch)
        .unwrap()
        .into_iter()
        .map(|summary| summary.id)
        .collect()
}

#[test]
fn every_preset_builds_a_valid_profile_for_its_architecture() {
    for arch in [HardwareArch::X86_64, HardwareArch::Aarch64] {
        for id in ids(arch) {
            let profile = preset_profile(&id);
            assert_eq!(profile.preset, id);
            assert_eq!(profile.arch, arch);
            profile.validate().unwrap();
        }
    }
}

#[test]
fn accounts_look_different_from_each_other() {
    let mut seen: Vec<(String, String, String)> = Vec::new();
    for seed in 0..16u8 {
        let profile = HardwareProfile::generate(HardwareArch::X86_64, [seed; 32], &[]).unwrap();
        let entry = (
            profile.preset.clone(),
            profile.system.uuid.to_string(),
            profile.nic.mac.clone(),
        );
        assert!(!seen.contains(&entry), "duplicate identity {entry:?}");
        seen.push(entry);
    }
    assert!(
        seen.iter()
            .map(|(preset, _, _)| preset)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 1
    );
}

#[test]
fn generated_serials_follow_the_vendor_formats() {
    for arch in [HardwareArch::X86_64, HardwareArch::Aarch64] {
        for id in ids(arch) {
            let preset = catalog::find(&id).unwrap().unwrap();
            let profile = preset_profile(&id);
            let serial = &profile.system.serial;
            assert!(
                serial.len() >= 7
                    && serial
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
                "{id}: {serial}"
            );
            assert!(profile.mac_octets().is_some(), "{id}");
            assert_eq!(profile.disks[0].wwn.len(), 16);
            assert!(profile.disks[0].wwn.starts_with(&preset.disk.wwn_prefix));
            assert_eq!(profile.memory.len(), preset.memory.len());
            assert_eq!(profile.usb.len(), preset.usb.len());
        }
    }
}

#[test]
fn a_generated_mac_address_belongs_to_the_network_card_vendor() {
    let profile = HardwareProfile::generate(HardwareArch::Aarch64, [3; 32], &[]).unwrap();
    let preset = catalog::find(&profile.preset).unwrap().unwrap();
    assert!(profile.nic.mac.starts_with(&format!("{}:", preset.nic.oui)));
    let octets = profile.mac_octets().unwrap();
    assert_eq!(octets[0] & 0b11, 0b00);
}

#[test]
fn a_broken_edit_is_refused() {
    let profile = HardwareProfile::generate(HardwareArch::X86_64, [1; 32], &[]).unwrap();
    for edit in [
        HardwareEdit {
            system_sku: Some("SK\u{7}U".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            board_asset_tag: Some("NVIDIA®".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            bios_release_date: Some("2024-09-13".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            disk_wwn: Some("not-a-wwn".into()),
            ..HardwareEdit::default()
        },
        HardwareEdit {
            cpu_brand: Some("Intel(R) Core(TM) i7-14700KF, 3.40GHz".into()),
            ..HardwareEdit::default()
        },
    ] {
        assert!(profile.edited(&edit, [2; 32]).is_err(), "{edit:?}");
    }
}

#[test]
fn disk_serials_that_could_break_a_vm_launch_are_invalid() {
    let mut profile = HardwareProfile::generate(HardwareArch::X86_64, [1; 32], &[]).unwrap();
    for serial in ["", "SSD,bootindex=1", "SSD=123", "SSD/123", "SSD\n123"] {
        profile.disks[0].serial = serial.into();
        let error = profile.validate().unwrap_err();
        assert!(error.to_string().contains("disk.serial"), "{error}");
    }
    profile.disks[0].serial = "SSD-1234_56.A B".into();
    profile.validate().unwrap();
}

#[test]
fn the_model_serials_and_uuids_can_be_repeated_but_not_changed() {
    let profile = HardwareProfile::generate(HardwareArch::X86_64, [3; 32], &[]).unwrap();
    let other = ids(HardwareArch::X86_64)
        .into_iter()
        .find(|id| id != &profile.preset)
        .unwrap();
    let text = || Some("OTHER-1".to_owned());
    let uuid = || Some("2b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d".to_owned());
    let none = HardwareEdit::default;
    for (name, edit) in [
        (
            "preset",
            HardwareEdit {
                preset: Some(other),
                ..none()
            },
        ),
        (
            "board.serial",
            HardwareEdit {
                board_serial: text(),
                ..none()
            },
        ),
        (
            "system.serial",
            HardwareEdit {
                system_serial: text(),
                ..none()
            },
        ),
        (
            "system.uuid",
            HardwareEdit {
                system_uuid: uuid(),
                ..none()
            },
        ),
        (
            "chassis.serial",
            HardwareEdit {
                chassis_serial: text(),
                ..none()
            },
        ),
        (
            "disk.serial",
            HardwareEdit {
                disk_serial: text(),
                ..none()
            },
        ),
        (
            "gpu.serial",
            HardwareEdit {
                gpu_serial: text(),
                ..none()
            },
        ),
        (
            "gpu.uuid",
            HardwareEdit {
                gpu_uuid: uuid(),
                ..none()
            },
        ),
    ] {
        let refused = profile.edited(&edit, [4; 32]).unwrap_err();
        assert!(
            matches!(refused, HardwareError::Field { field, .. } if field == name),
            "{name}: {refused}"
        );
    }

    let repeated = HardwareEdit {
        preset: Some(profile.preset.clone()),
        board_serial: Some(profile.board.serial.clone()),
        system_serial: Some(profile.system.serial.clone()),
        system_uuid: Some(profile.system.uuid.to_string().to_uppercase()),
        chassis_serial: Some(profile.chassis.serial.clone()),
        disk_serial: Some(profile.disks[0].serial.clone()),
        gpu_serial: Some(profile.gpu.serial.clone()),
        gpu_uuid: Some(profile.gpu.uuid.to_string()),
        system_sku: Some("MY-SKU".into()),
        ..none()
    };
    let mut expected = profile.clone();
    expected.system.sku = "MY-SKU".into();
    assert_eq!(profile.edited(&repeated, [5; 32]).unwrap(), expected);

    // Older clients may still send this; serials are never regenerated on request.
    let retired: HardwareEdit = serde_json::from_str(r#"{"reseed":true}"#).unwrap();
    assert_eq!(profile.edited(&retired, [6; 32]).unwrap(), profile);
}

#[test]
fn profiles_survive_a_json_round_trip() {
    for arch in [HardwareArch::X86_64, HardwareArch::Aarch64] {
        let profile = HardwareProfile::generate(arch, [7; 32], &[]).unwrap();
        let json = serde_json::to_string(&profile).unwrap();
        let parsed: HardwareProfile = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, profile);
        parsed.validate().unwrap();
    }
}

#[test]
fn the_two_architectures_never_mix() {
    let mut x86 = HardwareProfile::generate(HardwareArch::X86_64, [8; 32], &[]).unwrap();
    x86.preset = ids(HardwareArch::Aarch64).remove(0);
    assert!(matches!(
        x86.validate(),
        Err(HardwareError::WrongArch { .. })
    ));
}

fn preset_profile(id: &str) -> HardwareProfile {
    let arch = preset_summaries(HardwareArch::X86_64)
        .unwrap()
        .into_iter()
        .chain(preset_summaries(HardwareArch::Aarch64).unwrap())
        .find(|preset| preset.id == id)
        .unwrap()
        .arch;
    let others: Vec<String> = preset_summaries(arch)
        .unwrap()
        .into_iter()
        .map(|preset| preset.id)
        .filter(|other| other != id)
        .collect();
    HardwareProfile::generate(arch, [0x42; 32], &others).unwrap()
}

#[test]
fn memory_modules_match_the_ram_the_machine_got() {
    // DDR4 machines: every size the interface offers exists as one real module.
    let mut ddr4 = preset_profile("asrock-b550m-ryzen5-5600x");
    for (mib, gigabytes) in [
        (2048u32, "2"),
        (4096, "4"),
        (8192, "8"),
        (16_384, "16"),
        (32_768, "32"),
    ] {
        ddr4.fit_memory(mib, [7; 32]);
        assert_eq!(ddr4.memory.len(), 1, "{mib}");
        assert_eq!(ddr4.memory[0].size_mib, mib);
        assert!(ddr4.memory_summary.contains(gigabytes), "{mib}");
        assert!(ddr4.memory_summary.contains("DDR4"));
        ddr4.validate().unwrap();
    }

    // DDR5 starts at 8 GiB, so the smaller sizes describe their size without a part.
    let mut ddr5 = preset_profile("msi-mag-b760-i7-14700kf");
    for mib in [2048u32, 4096, 6144] {
        ddr5.fit_memory(mib, [7; 32]);
        assert!(ddr5.memory.is_empty(), "{mib}");
        ddr5.validate().unwrap();
    }
    for (mib, part) in [
        (8192u32, "KVR56U46BS6-8"),
        (16_384, "KVR56U46BS8-16"),
        (24_576, "KVR56U46BS8-24"),
        (32_768, "KVR56U46BD8-32"),
    ] {
        ddr5.fit_memory(mib, [7; 32]);
        assert_eq!(ddr5.memory[0].size_mib, mib);
        assert_eq!(ddr5.memory[0].part_number, part);
        ddr5.validate().unwrap();
    }
}

#[test]
fn a_size_no_module_has_is_described_without_inventing_a_part() {
    let mut desktop = preset_profile("msi-mag-b760-i7-14700kf");
    desktop.fit_memory(6144, [7; 32]);
    assert!(desktop.memory.is_empty());
    assert!(
        desktop.memory_summary.contains('6'),
        "{}",
        desktop.memory_summary
    );
    desktop.validate().unwrap();
}

#[test]
fn soldered_memory_reports_no_modules() {
    for id in ["apple-macbook-air-13-m2", "lenovo-thinkpad-t14-i7-1365u"] {
        let mut profile = preset_profile(id);
        assert!(profile.memory.is_empty(), "{id}");
        profile.fit_memory(4096, [3; 32]);
        assert!(profile.memory.is_empty(), "{id}");
        assert!(profile.memory_summary.contains('4'), "{id}");
        profile.validate().unwrap();
    }
}

#[test]
fn a_mac_profile_can_be_made_to_look_like_the_mac_it_runs_on() {
    let mut profile = preset_profile("apple-macbook-air-13-m2");
    profile
        .adopt_host(&HostIdentity {
            model_name: "MacBook Pro".into(),
            model_id: "Mac17,8".into(),
            chip: "Apple M5 Pro".into(),
            firmware: "20457.41.3".into(),
        })
        .unwrap();
    assert_eq!(profile.system.product, "Mac17,8");
    assert_eq!(profile.system.family, "MacBook Pro");
    assert_eq!(profile.cpu.brand, "Apple M5 Pro");
    assert_eq!(profile.bios.version, "20457.41.3");
    assert_eq!(profile.chassis.kind, 10);
    assert!(profile.preset_label.contains("Mac17,8"));
    profile.validate().unwrap();

    let refused = profile.adopt_host(&HostIdentity {
        model_name: "ThinkCentre".into(),
        model_id: "30D1".into(),
        chip: "Intel".into(),
        firmware: "1".into(),
    });
    assert!(refused.is_err());
}
