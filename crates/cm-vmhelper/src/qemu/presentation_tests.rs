#![allow(clippy::unwrap_used)]

use cm_model::{DiskModel, HardwareArch, HardwareProfile, NicModel};

use super::{arguments, tests};

pub(super) fn new_request() -> cm_vmhelper::protocol::ConfigureRequest {
    let mut request = tests::request();
    let profile =
        HardwareProfile::generate_new(HardwareArch::Aarch64, [0x77; 32], &[], 2048).unwrap();
    let mut identity = profile.disks[0].clone();
    identity.serial.truncate(20);
    identity.model.truncate(40);
    identity.firmware.truncate(8);
    request.disk_serial = Some(identity.serial.clone());
    request.disk_identity = Some(identity);
    request.smbios = vec![format!(
        "type=3,manufacturer={},version={},serial={},asset={}",
        profile.chassis.manufacturer,
        profile.chassis.version,
        profile.chassis.serial,
        profile.chassis.asset_tag,
    )];
    request.presentation = profile.presentation;
    request
}

fn numbers() -> super::Numbers<'static> {
    let mut numbers = tests::numbers();
    numbers.chassis = Some(std::path::Path::new(
        "/private/cm-smbios-test/chassis,one.bin",
    ));
    numbers
}

#[test]
fn the_cpu_and_devices_reach_the_hvf_process_without_changing_its_network() {
    let mut request = new_request();
    let presentation = request.presentation.as_mut().unwrap();
    presentation.nic = NicModel::Vmxnet3;
    presentation.disk = DiskModel::NvmeIntel;
    let cpu = format!("host,midr={:#x}", presentation.arm_cpu.unwrap().midr());
    let args = arguments(&request, numbers()).unwrap();
    assert!(args.windows(2).any(|pair| pair == ["-cpu", cpu.as_str()]));
    assert!(args.windows(2).any(|pair| pair == ["-accel", "hvf"]));
    assert!(
        args.iter()
            .any(|arg| arg.starts_with("nvme,id=root-controller,serial="))
    );
    assert!(args.iter().any(|arg| {
        arg.starts_with("nvme-ns,drive=root,bus=root-controller,nsid=1,bootindex=0,eui64=0x")
    }));
    assert!(args.iter().any(|arg| arg == "virtio-blk-pci,drive=seed"));
    assert!(
        args.iter().any(
            |arg| arg == "vmxnet3,id=managed-net,netdev=managed,mac=02:00:00:00:00:01,romfile="
        )
    );
    assert_eq!(args.iter().filter(|arg| *arg == "-netdev").count(), 1);
    assert!(
        !args
            .iter()
            .any(|arg| arg.contains("tcg") || arg.contains("user,"))
    );
}

#[test]
fn the_wire_cannot_select_unknown_cpu_or_device_models() {
    let original = serde_json::to_value(new_request()).unwrap();
    for (field, invalid) in [
        ("armCpu", "anything"),
        ("nic", "e1000"),
        ("disk", "file=/private/secret"),
        ("gpu", "bad"),
        ("usb", "bad"),
    ] {
        let mut value = original.clone();
        value["presentation"][field] = invalid.into();
        assert!(serde_json::from_value::<cm_vmhelper::protocol::ConfigureRequest>(value).is_err());
    }
}

#[test]
fn a_cross_architecture_cpu_or_incomplete_nvme_identity_is_refused() {
    let mut request = new_request();
    request.presentation.as_mut().unwrap().arm_cpu = None;
    assert!(arguments(&request, numbers()).is_err());
    let mut request = new_request();
    request.disk_identity.as_mut().unwrap().wwn = "bad,bootindex=9".into();
    assert!(arguments(&request, numbers()).is_err());
    let mut request = new_request();
    request.disk_identity = None;
    assert!(arguments(&request, numbers()).is_err());
}

#[test]
fn the_standard_binary_chassis_input_uses_only_the_private_helper_path() {
    let request = new_request();
    let args = arguments(&request, numbers()).unwrap();
    assert!(
        args.windows(2)
            .any(|pair| pair == ["-smbios", "file=/private/cm-smbios-test/chassis,,one.bin"])
    );
    assert!(!args.iter().any(|value| value.starts_with("type=3,")));
    assert!(arguments(&request, tests::numbers()).is_err());
    assert!(arguments(&tests::request(), numbers()).is_err());
    let mut legacy = request;
    legacy.presentation.as_mut().unwrap().chassis_type = None;
    let args = arguments(&legacy, tests::numbers()).unwrap();
    assert!(args.iter().any(|value| value.starts_with("type=3,")));
    assert!(!args.iter().any(|value| value.contains("cm-smbios-test")));
}
