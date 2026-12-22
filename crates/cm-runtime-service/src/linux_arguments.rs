use std::io;
use std::path::Path;

pub(crate) fn build(
    request: &crate::linux::Linux,
    firmware: &Path,
    variables: &Path,
    disk: &Path,
    seed: &Path,
    chassis: Option<&Path>,
    pic_off: bool,
) -> io::Result<Vec<String>> {
    request.validate()?;
    if request.chassis_table()?.is_some() != chassis.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "missing or unexpected chassis table",
        ));
    }
    let presentation = request.presentation.as_ref();
    let cpu = crate::linux_cpu_policy::model(request.cpu_brand.as_deref());
    let mut args = [
        "-no-user-config",
        "-nodefaults",
        "-no-reboot",
        "-S",
        "-display",
        "none",
        "-monitor",
        "none",
        "-chardev",
        "ringbuf,id=cm-uart-log,size=65536",
        "-serial",
        "chardev:cm-uart-log",
        "-chardev",
        "ringbuf,id=cm-hvc-log,size=65536",
        "-qmp",
        "stdio",
        "-machine",
    ]
    .into_iter()
    .chain([
        crate::linux_cpu_policy::machine(pic_off),
        "-accel",
        "whpx",
        "-cpu",
        cpu.as_str(),
    ])
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let mut add = |key: &str, value: String| {
        args.extend([key.to_owned(), value]);
    };
    for value in &request.smbios {
        if chassis.is_some() && value.starts_with("type=3,") {
            continue;
        }
        add("-smbios", value.clone());
    }
    if let Some(chassis) = chassis {
        add("-smbios", file(chassis)?);
    }
    add("-name", format!("guest={}", request.account));
    add("-smp", request.cpus.to_string());
    add("-m", request.memory_mib.to_string());
    add(
        "-drive",
        drive(firmware, "if=pflash,unit=0,format=raw,readonly=on")?,
    );
    add("-drive", drive(variables, "if=pflash,unit=1,format=raw")?);
    add(
        "-drive",
        drive(disk, "if=none,id=root,format=raw,cache=writeback")?,
    );
    for device in crate::linux::devices::root(
        presentation,
        request.disk_serial.as_deref(),
        request.disk_identity.as_ref(),
    )? {
        add("-device", device);
    }
    add(
        "-drive",
        drive(seed, "if=none,id=seed,format=raw,readonly=on")?,
    );
    add("-device", "virtio-blk-pci,drive=seed".into());
    add(
        "-netdev",
        format!(
            "stream,id=managed,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port={}",
            request.ethernet_port
        ),
    );
    add(
        "-device",
        crate::linux::devices::nic(presentation, &request.mac),
    );
    add("-device", crate::linux::devices::gpu(presentation).into());
    add("-device", crate::linux::devices::usb(presentation).into());
    add("-device", "usb-kbd,bus=xhci.0".into());
    add("-device", "usb-tablet,bus=xhci.0".into());
    add("-device", "virtio-serial-pci".into());
    add("-device", "virtconsole,chardev=cm-hvc-log".into());
    add(
        "-chardev",
        format!(
            "socket,id=management,host=127.0.0.1,port={},server=off,nodelay=on",
            request.management_port
        ),
    );
    add(
        "-device",
        "virtserialport,chardev=management,name=org.claude-manager.management".into(),
    );
    if let Some(device) = crate::linux_memory_policy::device() {
        add("-device", device.into());
    }
    Ok(args)
}

fn drive(path: &Path, options: &str) -> io::Result<String> {
    Ok(format!("{},{}", file(path)?, options))
}

fn file(path: &Path) -> io::Result<String> {
    let text = path
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))
        .ok_or_else(|| io::Error::other("invalid Linux drive path"))?;
    Ok(format!("file={}", text.replace(',', ",,")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_paths_keep_each_disk_in_its_original_role() {
        let install = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Claude Manager";
        let storage = r"\\?\Volume{abcdef01-2345-6789-abcd-ef0123456789}\Users\test\vm";
        let firmware =
            crate::launch_path::volume_path(&format!("{install}\\OVMF_CODE.fd")).unwrap();
        let variables =
            crate::launch_path::volume_path(&format!("{storage}\\uefi-vars.fd")).unwrap();
        let disk = crate::launch_path::volume_path(&format!("{storage}\\disk.img")).unwrap();
        let seed = crate::launch_path::volume_path(&format!("{storage}\\seed.img")).unwrap();
        let request = crate::linux::Linux {
            account: uuid::Uuid::from_u128(1),
            release_id: "test".into(),
            cpus: 4,
            memory_mib: 4096,
            mac: "02:01:02:03:04:05".into(),
            ethernet_port: 40001,
            management_port: 40002,
            smbios: Vec::new(),
            disk_serial: None,
            presentation: None,
            disk_identity: None,
            cpu_brand: None,
            storage: None,
        };
        let args = build(&request, &firmware, &variables, &disk, &seed, None, false).unwrap();
        assert_eq!(
            args.windows(2)
                .filter(|pair| matches!(pair[0].as_str(), "-accel" | "-cpu"))
                .map(|pair| (pair[0].as_str(), pair[1].as_str()))
                .collect::<Vec<_>>(),
            [
                ("-accel", "whpx"),
                (
                    "-cpu",
                    "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes,+pclmulqdq"
                )
            ]
        );
        let without_pic = build(&request, &firmware, &variables, &disk, &seed, None, true).unwrap();
        assert_eq!(
            args[..18],
            [
                "-no-user-config",
                "-nodefaults",
                "-no-reboot",
                "-S",
                "-display",
                "none",
                "-monitor",
                "none",
                "-chardev",
                "ringbuf,id=cm-uart-log,size=65536",
                "-serial",
                "chardev:cm-uart-log",
                "-chardev",
                "ringbuf,id=cm-hvc-log,size=65536",
                "-qmp",
                "stdio",
                "-machine",
                "q35",
            ]
        );
        assert_eq!(
            args[18..22],
            [
                "-accel",
                "whpx",
                "-cpu",
                "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes,+pclmulqdq"
            ]
        );
        let mut expected = args.clone();
        expected[17] = "q35,pic=off".into();
        assert_eq!(without_pic, expected);
        assert!(!args.iter().any(|argument| argument.contains("pic=off")));
        assert!(!args.iter().any(|argument| argument.contains("tcg")
            || argument == "qemu64"
            || argument.contains("accel=")));
        let drives = args
            .windows(2)
            .filter(|pair| pair[0] == "-drive")
            .map(|pair| pair[1].as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            drives,
            [
                format!("file={install}\\OVMF_CODE.fd,if=pflash,unit=0,format=raw,readonly=on"),
                format!("file={storage}\\uefi-vars.fd,if=pflash,unit=1,format=raw"),
                format!("file={storage}\\disk.img,if=none,id=root,format=raw,cache=writeback"),
                format!("file={storage}\\seed.img,if=none,id=seed,format=raw,readonly=on"),
            ]
        );
        assert!(args.windows(2).any(|pair| pair == ["-qmp", "stdio"]));
        assert!(args.iter().any(|argument| argument == "-S"));
        assert!(
            args.windows(2)
                .any(|pair| { pair == ["-chardev", "ringbuf,id=cm-uart-log,size=65536"] })
        );
        assert!(
            args.windows(2)
                .any(|pair| { pair == ["-chardev", "ringbuf,id=cm-hvc-log,size=65536"] })
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-serial", "chardev:cm-uart-log"])
        );
        assert!(
            args.windows(2)
                .any(|pair| { pair == ["-device", "virtconsole,chardev=cm-hvc-log"] })
        );
        assert!(args.windows(2).any(|pair| {
            pair == [
                "-device",
                "virtserialport,chardev=management,name=org.claude-manager.management",
            ]
        }));
        assert!(args.windows(2).any(|pair| {
            pair == [
                "-device",
                "virtio-net-pci,id=managed-net,netdev=managed,mac=02:01:02:03:04:05,romfile=",
            ]
        }));
        for device in [
            "virtio-gpu-pci",
            "qemu-xhci,id=xhci",
            "usb-kbd,bus=xhci.0",
            "usb-tablet,bus=xhci.0",
        ] {
            assert!(args.windows(2).any(|pair| pair == ["-device", device]));
        }
        assert!(args.windows(2).any(|pair| {
            pair == [
                "-netdev",
                "stream,id=managed,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port=40001",
            ]
        }));
        let devices: Vec<_> = args
            .windows(2)
            .filter(|pair| pair[0] == "-device")
            .map(|pair| pair[1].as_str())
            .collect();
        let balloon = crate::linux_memory_policy::device();
        assert_eq!(
            devices.last() == Some(&crate::linux_memory_policy::BALLOON),
            balloon.is_some()
        );
        assert_eq!(
            devices
                .iter()
                .filter(|device| device.contains("balloon"))
                .count(),
            usize::from(balloon.is_some())
        );
    }

    #[test]
    fn volume_path_commas_remain_literal_file_name_characters() {
        let path = crate::launch_path::volume_path(
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\account,one\disk.img",
        )
        .unwrap();
        assert_eq!(
            drive(&path, "format=raw").unwrap(),
            r"file=\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\account,,one\disk.img,format=raw"
        );
        assert!(drive(Path::new("disk\n.img"), "format=raw").is_err());
        assert!(drive(Path::new("disk\0.img"), "format=raw").is_err());
    }

    fn chassis_request() -> crate::linux::Linux {
        let profile = cm_model::HardwareProfile::generate_new(
            cm_model::HardwareArch::X86_64,
            [37; 32],
            &[],
            4096,
        )
        .unwrap();
        let serial: String = profile.disks[0].serial.chars().take(20).collect();
        let mut disk = profile.disks[0].clone();
        disk.serial.clone_from(&serial);
        crate::linux::Linux {
            account: uuid::Uuid::from_u128(1),
            release_id: "test".into(),
            cpus: 4,
            memory_mib: 4096,
            mac: profile.nic.mac,
            ethernet_port: 40001,
            management_port: 40002,
            smbios: vec![format!(
                "type=3,manufacturer={},version={},serial={},asset={}",
                profile.chassis.manufacturer,
                profile.chassis.version,
                profile.chassis.serial,
                profile.chassis.asset_tag
            )],
            disk_serial: Some(serial),
            disk_identity: Some(disk),
            cpu_brand: Some(profile.cpu.brand),
            presentation: profile.presentation,
            storage: None,
        }
    }

    #[test]
    fn the_stock_qemu_binary_chassis_input_uses_only_the_supplied_pinned_path() {
        let request = chassis_request();
        request.validate().unwrap();
        let bytes = request.chassis_table().unwrap().unwrap();
        assert_eq!(bytes[0], 3);
        assert_eq!(
            bytes[5],
            request.presentation.as_ref().unwrap().chassis_type.unwrap()
        );
        let path =
            Path::new(r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\vm\chassis,one.bin");
        let root = Path::new("root");
        let args = build(&request, root, root, root, root, Some(path), false).unwrap();
        assert!(args.windows(2).any(|pair| pair
            == [
                "-smbios",
                r"file=\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\vm\chassis,,one.bin"
            ]));
        assert!(!args.iter().any(|value| value.starts_with("type=3,")));
        assert!(build(&request, root, root, root, root, None, false).is_err());
        let mut legacy = request;
        legacy.presentation.as_mut().unwrap().chassis_type = None;
        assert!(build(&legacy, root, root, root, root, Some(path), false).is_err());
        let args = build(&legacy, root, root, root, root, None, false).unwrap();
        assert!(args.iter().any(|value| value.starts_with("type=3,")));
    }

    #[test]
    fn unknown_table_types_paths_and_out_of_range_enclosures_are_rejected_before_launch() {
        for field in [
            "type=3,file=C:/private/secret",
            "type=3",
            "type=11,value=unexpected",
        ] {
            let mut request = chassis_request();
            request.smbios = vec![field.into()];
            assert!(request.validate().is_err());
        }
        for kind in [0, 37, 128, 255] {
            let mut request = chassis_request();
            request.presentation.as_mut().unwrap().chassis_type = Some(kind);
            assert!(request.validate().is_err());
        }
    }
}
