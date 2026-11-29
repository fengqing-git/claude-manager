#![allow(clippy::unwrap_used)]

use super::*;

pub(super) fn request() -> ConfigureRequest {
    ConfigureRequest {
        protocol: cm_vmhelper::protocol::PROTOCOL_VERSION,
        instance_id: "3f2a-1".into(),
        cpus: 2,
        memory_mib: 2048,
        mac: "02:00:00:00:00:01".into(),
        qemu: "/q".into(),
        firmware: "/f".into(),
        root_disk: "/r".into(),
        seed_disk: "/s".into(),
        uefi_vars: "/v".into(),
        console_log: "/c".into(),
        lock_path: "/l".into(),
        owner_uid: 501,
        owner_gid: 20,
        shares: Vec::new(),
        smbios: Vec::new(),
        disk_serial: None,
        presentation: None,
        disk_identity: None,
        hidden: Vec::new(),
    }
}

pub(super) fn numbers() -> Numbers<'static> {
    Numbers {
        firmware: 10,
        variables: 11,
        variables_read: 12,
        root: 13,
        root_read: 14,
        seed: 15,
        chassis: None,
        ethernet: 16,
        management: 17,
        qmp: 18,
        filesystem: 19,
        console: 20,
        uart: 21,
    }
}

#[test]
fn the_launch_is_paused_on_hvf_with_only_the_managed_network() {
    let args = arguments(&request(), numbers()).unwrap();
    assert!(args.contains(&"-S".to_owned()));
    assert!(args.windows(2).any(|pair| pair == ["-accel", "hvf"]));
    assert_eq!(args.iter().filter(|arg| *arg == "-accel").count(), 1);
    assert_eq!(args.iter().filter(|arg| *arg == "-netdev").count(), 1);
    assert!(
        args.iter()
            .any(|arg| arg.starts_with("stream,id=managed,server=off,addr.type=fd,addr.str=16"))
    );
    for forbidden in ["tcg", "user,", "hostfwd", "vmnet", "tap,"] {
        assert!(
            !args.iter().any(|arg| arg.contains(forbidden)),
            "{forbidden}"
        );
    }
    for device in [
        "virtio-gpu-pci",
        "qemu-xhci,id=xhci",
        "usb-kbd,bus=xhci.0",
        "usb-tablet,bus=xhci.0",
    ] {
        assert!(args.windows(2).any(|pair| pair == ["-device", device]));
    }
}

#[test]
fn the_balloon_only_reports_free_pages_and_comes_last() {
    let args = arguments(&request(), numbers()).unwrap();
    let devices: Vec<_> = args
        .windows(2)
        .filter(|pair| pair[0] == "-device")
        .map(|pair| pair[1].as_str())
        .collect();
    assert_eq!(
        devices.last(),
        Some(&"virtio-balloon-pci,free-page-reporting=on")
    );
    assert_eq!(
        devices
            .iter()
            .filter(|device| device.contains("balloon"))
            .count(),
        1
    );
}

#[test]
fn no_argument_names_a_path_on_disk() {
    let args = arguments(&request(), numbers()).unwrap();
    for arg in &args {
        if let Some(file) = arg.split(',').find_map(|part| part.strip_prefix("file=")) {
            assert!(file.starts_with("/dev/fdset/"), "{arg}");
        }
    }
}

#[test]
fn the_root_disk_serial_reaches_qemu() {
    let mut request = request();
    request.disk_serial = Some("NVME-1234-ABCD".into());

    let args = arguments(&request, numbers()).unwrap();

    assert!(args.iter().any(|argument| {
        argument == "virtio-blk-pci,drive=root,bootindex=0,serial=NVME-1234-ABCD"
    }));
}

#[test]
fn invalid_settings_are_refused() {
    let mut bad = request();
    bad.cpus = 0;
    assert!(arguments(&bad, numbers()).is_err());
    let mut bad = request();
    bad.memory_mib = 1;
    assert!(arguments(&bad, numbers()).is_err());
    let mut bad = request();
    bad.instance_id = "a,b".into();
    assert!(arguments(&bad, numbers()).is_err());
    let mut bad = request();
    bad.mac = "02:00:00:00:00:01,x=y".into();
    assert!(arguments(&bad, numbers()).is_err());
    let mut bad = request();
    bad.disk_serial = Some("not,an=argument".into());
    assert!(arguments(&bad, numbers()).is_err());
    let mut bad = request();
    bad.disk_serial = Some("123456789012345678901".into());
    assert!(arguments(&bad, numbers()).is_err());
    let mut bad = request();
    bad.smbios = vec!["type=11,value=unexpected".into()];
    assert!(arguments(&bad, numbers()).is_err());
}
