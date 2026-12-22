//! `CM_HOME=<isolated base cache> CM_VMHELPER=<staged helper> cargo test -p cm-instance
//! --test disk_identity_real -- --ignored --nocapture --test-threads=1`.
//! Uses temporary disks, the ordinary helper sandbox, and an isolated Ethernet peer.

#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used)]

#[path = "../../cm-vm/tests/hardware_real/fixture.rs"]
mod fixture;
#[path = "../../cm-vm/tests/hardware_real/network.rs"]
mod network;

use std::path::PathBuf;

use cm_instance::InstanceDir;
use cm_model::{HardwareArch, HardwareProfile};
use cm_vm::disk;
use cm_vm::image::{ImageCache, ImageSource};
use fixture::Machine;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn filesystems(actual: &Value) -> Value {
    fn collect(devices: &[Value], output: &mut Vec<Value>) {
        for device in devices {
            if !device["uuid"].is_null() {
                output.push(json!({
                    "uuid": device["uuid"],
                    "partuuid": device["partuuid"],
                    "type": device["type"],
                }));
            }
            if let Some(children) = device["children"].as_array() {
                collect(children, output);
            }
        }
    }
    let mut output = Vec::new();
    collect(
        actual["blocks"]["blockdevices"].as_array().unwrap(),
        &mut output,
    );
    output.sort_by_key(|value| value["uuid"].as_str().unwrap().to_owned());
    Value::Array(output)
}

async fn prepare(machine: &Machine) -> Value {
    let home = PathBuf::from(std::env::var_os("CM_HOME").unwrap());
    let image = ImageCache::new(
        home.join("components/linux"),
        home.join("downloads"),
        ImageSource::default(),
    )
    .unwrap()
    .current()
    .unwrap()
    .unwrap();
    std::fs::write(machine.directory.path().join(".creating"), b"").unwrap();
    let seed_before = Sha256::digest(std::fs::read(&machine.spec.seed_disk).unwrap());
    // An account's folder is named by its id, which the fixture's is not.
    let dir = InstanceDir::new(&home, Uuid::parse_str(&machine.spec.id).unwrap());
    std::fs::rename(machine.directory.path(), dir.root()).unwrap();
    let (hypervisor, user) = (&machine.hypervisor, &machine.user);
    let report = cm_instance::initialize_disk_identity(hypervisor, &image.disk, &dir, user).await;
    std::fs::rename(dir.root(), machine.directory.path()).unwrap();
    let report = report.unwrap();
    assert_eq!(
        seed_before,
        Sha256::digest(std::fs::read(&machine.spec.seed_disk).unwrap())
    );
    assert!(!machine.directory.path().join("instance.json").exists());
    report
}

#[tokio::test]
#[ignore = "boots isolated maintenance and account VMs; see file header"]
async fn new_disk_identities_are_distinct_bootable_stable_and_survive_growth() {
    let first =
        HardwareProfile::generate_new(HardwareArch::Aarch64, [0x61; 32], &[], 2048).unwrap();
    let second = HardwareProfile::generate_new(
        HardwareArch::Aarch64,
        [0x62; 32],
        std::slice::from_ref(&first),
        2048,
    )
    .unwrap();
    let mut a = Machine::staged(first).await;
    let mut b = Machine::staged(second).await;
    let a_report = prepare(&a).await;
    let b_report = prepare(&b).await;

    a.start().await;
    a.storage_marker(true).await;
    a.check_network().await;
    let a_before = a.inventory().await;
    a.stop().await;
    b.start().await;
    b.storage_marker(true).await;
    b.check_network().await;
    let b_before = b.inventory().await;
    assert_eq!(
        a_before["dmi"]["chassis_type"],
        a.profile.chassis.kind.to_string()
    );
    assert_eq!(
        b_before["dmi"]["chassis_type"],
        b.profile.chassis.kind.to_string()
    );
    let a_ids = filesystems(&a_before);
    let b_ids = filesystems(&b_before);
    assert_eq!(a_ids.as_array().unwrap().len(), 3);
    assert_eq!(b_ids.as_array().unwrap().len(), 3);
    for (identities, report) in [(&a_ids, &a_report), (&b_ids, &b_report)] {
        for field in ["rootUuid", "efiUuid"] {
            assert!(
                identities
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|value| value["uuid"] == report[field])
            );
        }
    }
    for first in a_ids.as_array().unwrap() {
        assert_ne!(first["uuid"], "1234-5678");
        for second in b_ids.as_array().unwrap() {
            assert_ne!(first["uuid"], second["uuid"]);
            if !first["partuuid"].is_null() && !second["partuuid"].is_null() {
                assert_ne!(first["partuuid"], second["partuuid"]);
            }
        }
    }
    b.restart().await;
    assert_eq!(b_ids, filesystems(&b.inventory().await));
    b.check_network().await;
    b.stop().await;

    let size_before = std::fs::metadata(&a.spec.root_disk).unwrap().len();
    disk::grow_disk(&a.spec.root_disk, size_before + (1 << 30)).unwrap();
    a.restart().await;
    let a_after = a.inventory().await;
    assert_eq!(a_ids, filesystems(&a_after));
    assert!(
        a_after["root_filesystem_bytes"].as_u64().unwrap()
            > a_before["root_filesystem_bytes"].as_u64().unwrap()
    );
    let boot_text = a_after["boot_config"].to_string().to_ascii_lowercase();
    for field in ["previousRootUuid", "previousEfiUuid", "previousDiskGuid"] {
        assert!(!boot_text.contains(&a_report[field].as_str().unwrap().to_ascii_lowercase()));
    }
    for part in a_report["partitions"].as_array().unwrap() {
        assert!(!boot_text.contains(part["previousGuid"].as_str().unwrap()));
    }
    a.check_network().await;
    a.stop().await;
    println!(
        "{}",
        json!({
            "a_report": a_report,
            "b_report": b_report,
            "a_before": a_before,
            "a_after": a_after,
            "b_before": b_before,
            "disk_grew": std::fs::metadata(&a.spec.root_disk).unwrap().len() > size_before,
        })
    );
}

#[tokio::test]
#[ignore = "boots an isolated legacy VM; see file header"]
async fn legacy_configuration_keeps_its_existing_filesystems_and_can_restart() {
    let profile =
        HardwareProfile::generate_for(HardwareArch::Aarch64, [0x63; 32], &[], 2048).unwrap();
    let mut machine = Machine::new(profile).await;
    let before = machine.inventory().await;
    machine.check_network().await;
    machine.restart().await;
    let after = machine.inventory().await;
    assert_eq!(filesystems(&before), filesystems(&after));
    assert_eq!(before["dmi"], after["dmi"]);
    machine.check_network().await;
    machine.stop().await;
    println!(
        "{}",
        json!({"legacy_before": before, "legacy_after": after})
    );
}

#[tokio::test]
#[ignore = "initializes a sparse 1 TiB disk in an isolated maintenance VM; see file header"]
async fn a_terabyte_sparse_new_disk_can_initialize_its_identity() {
    use std::os::unix::fs::MetadataExt;

    let profile =
        HardwareProfile::generate_new(HardwareArch::Aarch64, [0x64; 32], &[], 2048).unwrap();
    let machine = Machine::staged(profile).await;
    let capacity = 1 << 40;
    disk::grow_disk(&machine.spec.root_disk, capacity).unwrap();
    let before = std::fs::metadata(&machine.spec.root_disk).unwrap();
    assert_eq!(before.len(), capacity);
    assert!(before.blocks() * 512 < capacity / 16);

    let report = prepare(&machine).await;
    let after = std::fs::metadata(&machine.spec.root_disk).unwrap();
    assert_eq!(after.len(), capacity);
    assert!(after.blocks() * 512 < capacity / 16);
    assert_eq!(report["complete"], true);
    assert_ne!(report["rootUuid"], report["previousRootUuid"]);
    assert_ne!(report["efiUuid"], report["previousEfiUuid"]);
    assert_ne!(report["diskGuid"], report["previousDiskGuid"]);
    println!(
        "{}",
        json!({
            "terabyte_report": report,
            "capacity_bytes": capacity,
            "allocated_bytes_before": before.blocks() * 512,
            "allocated_bytes_after": after.blocks() * 512,
        })
    );
}
