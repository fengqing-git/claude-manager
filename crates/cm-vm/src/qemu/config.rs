//! Explicit QEMU arguments: no default NICs, no user networking, no TCG fallback.

use std::ffi::OsString;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};

use super::{devices, smbios};
use crate::{VmError, VmSpec};

#[cfg(windows)]
use cm_runtime_service::linux_cpu_policy;
#[cfg(all(test, not(windows)))]
#[path = "../../../cm-runtime-service/src/linux_cpu_policy.rs"]
mod linux_cpu_policy;

#[cfg(windows)]
use cm_runtime_service::linux_memory_policy;
#[cfg(not(windows))]
#[path = "../../../cm-runtime-service/src/linux_memory_policy.rs"]
mod linux_memory_policy;

#[cfg(any(windows, test))]
const CPU_ARGUMENTS: [&str; 4] = linux_cpu_policy::ARGUMENTS;
#[cfg(not(any(windows, test)))]
const CPU_ARGUMENTS: [&str; 4] = ["-accel", "whpx", "-cpu", "qemu64"];

#[derive(Debug, Clone)]
pub struct QemuFiles {
    pub executable: PathBuf,
    pub firmware_code: PathBuf,
    pub firmware_variables: PathBuf,
}

/// Values must name already-bound, private listeners owned by this launch.
#[derive(Debug, Clone, Copy)]
pub struct Endpoints {
    pub ethernet: SocketAddrV4,
    pub management: SocketAddrV4,
}

pub fn arguments(
    spec: &VmSpec,
    files: &QemuFiles,
    endpoints: Endpoints,
) -> Result<Vec<OsString>, VmError> {
    if spec.cpus == 0 || spec.cpus > 64 || !(256..=1_048_576).contains(&spec.memory_mib) {
        return Err(VmError::InvalidSpec(
            "invalid x64 CPU or memory allocation".into(),
        ));
    }
    if spec.nics.len() != 1 || spec.nics[0].mtu != 1500 {
        return Err(VmError::InvalidSpec(
            "WHPX requires one 1500-byte managed NIC".into(),
        ));
    }
    if spec.id.is_empty() || spec.id.len() > 128 || spec.id.chars().any(char::is_control) {
        return Err(VmError::InvalidSpec("invalid VM identifier".into()));
    }
    for address in [endpoints.ethernet, endpoints.management] {
        if *address.ip() != std::net::Ipv4Addr::LOCALHOST || address.port() == 0 {
            return Err(VmError::InvalidSpec(
                "QEMU channels must use bound loopback ports".into(),
            ));
        }
    }
    if endpoints.ethernet == endpoints.management {
        return Err(VmError::InvalidSpec(
            "QEMU channels must be independent".into(),
        ));
    }
    if let Some(profile) = &spec.hardware {
        profile
            .validate()
            .map_err(|error| VmError::InvalidSpec(error.to_string()))?;
        if let Some(presentation) = &profile.presentation {
            presentation
                .validate(cm_model::HardwareArch::X86_64)
                .map_err(|error| VmError::InvalidSpec(error.to_string()))?;
        }
    }
    let presentation = spec
        .hardware
        .as_ref()
        .and_then(|profile| profile.presentation.as_ref());
    let disk_identity = spec.hardware.as_ref().and_then(devices::disk_identity);
    let cpu_brand = spec
        .hardware
        .as_ref()
        .filter(|profile| profile.presentation.is_some())
        .map(|profile| {
            // x86 `-cpu` has no comma escape; see `linux_cpu_policy::model`.
            profile
                .cpu
                .brand
                .chars()
                .filter(|character| *character != ',')
                .take(48)
                .collect::<String>()
        });
    #[cfg(any(windows, test))]
    let cpu = linux_cpu_policy::model(cpu_brand.as_deref());
    #[cfg(not(any(windows, test)))]
    let cpu = cpu_brand.as_deref().map_or_else(
        || CPU_ARGUMENTS[3].to_owned(),
        |brand| format!("{},model-id={brand}", CPU_ARGUMENTS[3]),
    );
    // Checked only: the runtime service builds the launch arguments and decides `pic=off`.
    #[cfg(any(windows, test))]
    let machine = linux_cpu_policy::machine(false);
    #[cfg(not(any(windows, test)))]
    let machine = "q35";
    let mut result: Vec<OsString> = [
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
        machine,
        CPU_ARGUMENTS[0],
        CPU_ARGUMENTS[1],
        CPU_ARGUMENTS[2],
        cpu.as_str(),
    ])
    .map(OsString::from)
    .collect();
    let mut arg = |key: &str, value: OsString| {
        result.push(key.into());
        result.push(value);
    };
    arg("-name", format!("guest={}", escape(&spec.id)).into());
    arg("-smp", spec.cpus.to_string().into());
    arg("-m", spec.memory_mib.to_string().into());
    arg(
        "-drive",
        drive(
            &files.firmware_code,
            "if=pflash,unit=0,format=raw,readonly=on",
        )?,
    );
    arg(
        "-drive",
        drive(&files.firmware_variables, "if=pflash,unit=1,format=raw")?,
    );
    arg(
        "-drive",
        drive(
            &spec.root_disk,
            "if=none,id=root,format=raw,cache=writeback",
        )?,
    );
    let root_serial = spec
        .hardware
        .as_ref()
        .and_then(|profile| profile.disks.first())
        .map(|disk| disk.serial.chars().take(20).collect::<String>());
    for device in devices::root(presentation, root_serial.as_deref(), disk_identity.as_ref())? {
        arg("-device", device.into());
    }
    arg(
        "-drive",
        drive(&spec.seed_disk, "if=none,id=seed,format=raw,readonly=on")?,
    );
    arg("-device", "virtio-blk-pci,drive=seed".into());
    arg(
        "-netdev",
        format!(
            "stream,id=managed,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port={}",
            endpoints.ethernet.port()
        )
        .into(),
    );
    arg(
        "-device",
        devices::nic(presentation, &spec.nics[0].mac.to_string()).into(),
    );
    arg("-device", devices::gpu(presentation).into());
    arg("-device", devices::usb(presentation).into());
    arg("-device", "usb-kbd,bus=xhci.0".into());
    arg("-device", "usb-tablet,bus=xhci.0".into());
    arg("-device", "virtio-serial-pci".into());
    arg("-device", "virtconsole,chardev=cm-hvc-log".into());
    arg(
        "-chardev",
        format!(
            "socket,id=management,host=127.0.0.1,port={},server=off,nodelay=on",
            endpoints.management.port()
        )
        .into(),
    );
    arg(
        "-device",
        "virtserialport,chardev=management,name=org.claude-manager.management".into(),
    );
    // Last, so existing VMs keep every PCI slot.
    if let Some(device) = linux_memory_policy::device() {
        arg("-device", device.into());
    }
    // The machine the guest believes it runs on. The profile was validated when it was stored;
    // it is checked again here so a corrupted row can never reach the command line.
    if let Some(profile) = &spec.hardware {
        for value in smbios::values(profile)? {
            arg("-smbios", value.into());
        }
    }
    Ok(result)
}

fn drive(path: &Path, options: &str) -> Result<OsString, VmError> {
    if !path.is_absolute()
        || path
            .to_str()
            .is_none_or(|text| text.chars().any(char::is_control))
    {
        return Err(VmError::InvalidSpec(
            "QEMU paths must be absolute UTF-8 paths without control characters".into(),
        ));
    }
    Ok(format!(
        "file={},{}",
        escape(path.to_str().expect("checked UTF-8")),
        options
    )
    .into())
}

pub(super) fn escape(value: &str) -> String {
    value.replace(',', ",,")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // Test fixture construction must fail immediately on invalid inputs.
mod tests {
    use super::*;
    use crate::{MacAddress, NicSpec, ShareSet};

    fn fixture() -> (VmSpec, QemuFiles, Endpoints) {
        let base = std::env::current_dir().unwrap();
        (
            VmSpec {
                id: "fixture".into(),
                cpus: 2,
                memory_mib: 2048,
                root_disk: base.join("disk,one.img"),
                seed_disk: base.join("seed.img"),
                state_dir: base.clone(),
                hardware: None,
                guest_owner: crate::GuestOwner {
                    uid: 1000,
                    gid: 1000,
                },
                shares: ShareSet::default(),
                nics: vec![NicSpec {
                    mac: MacAddress::for_instance("fixture"),
                    mtu: 1500,
                }],
                hidden: Vec::new(),
                seed_identity: None,
            },
            QemuFiles {
                executable: base.join("cm-sandbox.exe"),
                firmware_code: base.join("code.fd"),
                firmware_variables: base.join("vars.fd"),
            },
            Endpoints {
                ethernet: "127.0.0.1:40001".parse().unwrap(),
                management: "127.0.0.1:40002".parse().unwrap(),
            },
        )
    }

    #[test]
    fn launch_is_paused_and_has_only_the_managed_network() {
        let (spec, files, endpoints) = fixture();
        let args = arguments(&spec, &files, endpoints).unwrap();
        let values: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert!(values.contains(&"-S"));
        // The app only validates; the service decides `pic=off`, so this stays the plain machine.
        assert!(values.windows(2).any(|pair| pair == ["-machine", "q35"]));
        assert!(!values.iter().any(|value| value.contains("pic=off")));
        assert_eq!(
            values
                .windows(2)
                .filter(|pair| matches!(pair[0], "-accel" | "-cpu"))
                .map(|pair| (pair[0], pair[1]))
                .collect::<Vec<_>>(),
            [
                ("-accel", "whpx"),
                (
                    "-cpu",
                    "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes,+pclmulqdq"
                )
            ]
        );
        assert_eq!(
            values.iter().filter(|value| **value == "-netdev").count(),
            1
        );
        assert!(!values.iter().any(|value| value.contains("hostfwd")
            || value.contains("user,")
            || value.contains("tcg")
            || *value == "qemu64"
            || value.contains("accel=")));
        assert!(values.iter().any(|value| value.contains("disk,,one.img")));
        let nic = format!(
            "virtio-net-pci,id=managed-net,netdev=managed,mac={},romfile=",
            spec.nics[0].mac
        );
        assert!(
            values
                .windows(2)
                .any(|pair| pair == ["-device", nic.as_str()])
        );
        assert!(values.windows(2).any(|pair| {
            pair == [
                "-netdev",
                "stream,id=managed,server=off,addr.type=inet,addr.host=127.0.0.1,addr.port=40001",
            ]
        }));
        for device in [
            "virtio-gpu-pci",
            "qemu-xhci,id=xhci",
            "usb-kbd,bus=xhci.0",
            "usb-tablet,bus=xhci.0",
        ] {
            assert!(values.windows(2).any(|pair| pair == ["-device", device]));
        }
        let devices: Vec<_> = values
            .windows(2)
            .filter(|pair| pair[0] == "-device")
            .map(|pair| pair[1])
            .collect();
        assert_eq!(
            devices.last() == Some(&linux_memory_policy::BALLOON),
            linux_memory_policy::FREE_PAGE_REPORTING
        );
    }

    #[test]
    fn a_new_x64_profile_changes_devices_without_changing_the_cpu_policy() {
        let (mut spec, files, endpoints) = fixture();
        let mut hardware = cm_model::HardwareProfile::generate_new(
            cm_model::HardwareArch::X86_64,
            [0x57; 32],
            &[],
            2048,
        )
        .unwrap();
        let presentation = hardware.presentation.as_mut().unwrap();
        presentation.nic = cm_model::NicModel::Vmxnet3;
        presentation.disk = cm_model::DiskModel::NvmeRedHat;
        hardware.disks[0].model = "Example, NVMe".into();
        hardware.cpu.brand = "Example CPU,-sse4.2,vendor=AuthenticAMD".into();
        spec.hardware = Some(hardware);

        let args = arguments(&spec, &files, endpoints).unwrap();
        let values: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
        let cpu = "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes,+pclmulqdq,model-id=Example CPU-sse4.2vendor=AuthenticAMD";
        assert!(values.windows(2).any(|pair| pair == ["-cpu", cpu]));
        assert!(
            values
                .iter()
                .any(|arg| arg.starts_with("nvme,id=root-controller,serial=")
                    && arg.contains("model=Example,, NVMe")
                    && arg.ends_with("use-intel-id=off"))
        );
        assert!(values.iter().any(|arg| {
            arg.starts_with("nvme-ns,drive=root,bus=root-controller,nsid=1,bootindex=0,eui64=0x")
        }));
        assert!(
            values
                .iter()
                .any(|arg| arg.starts_with("vmxnet3,id=managed-net,netdev=managed,mac="))
        );
        assert!(
            values
                .windows(2)
                .any(|pair| pair == ["-device", "virtio-blk-pci,drive=seed"])
        );
    }

    #[test]
    fn console_buffers_are_fixed_and_keep_the_management_port() {
        let (spec, files, endpoints) = fixture();
        let args = arguments(&spec, &files, endpoints).unwrap();
        let values: Vec<_> = args.iter().map(|arg| arg.to_str().unwrap()).collect();
        for pair in [
            ["-chardev", "ringbuf,id=cm-uart-log,size=65536"],
            ["-serial", "chardev:cm-uart-log"],
            ["-chardev", "ringbuf,id=cm-hvc-log,size=65536"],
            ["-device", "virtconsole,chardev=cm-hvc-log"],
            [
                "-device",
                "virtserialport,chardev=management,name=org.claude-manager.management",
            ],
        ] {
            assert!(values.windows(2).any(|actual| actual == pair));
        }
    }

    #[test]
    fn rejects_external_or_shared_channels_and_invalid_allocation() {
        let (mut spec, files, mut endpoints) = fixture();
        endpoints.management = endpoints.ethernet;
        assert!(arguments(&spec, &files, endpoints).is_err());
        endpoints.management = "192.0.2.1:40002".parse().unwrap();
        assert!(arguments(&spec, &files, endpoints).is_err());
        endpoints.management = "127.0.0.1:40002".parse().unwrap();
        spec.cpus = 0;
        assert!(arguments(&spec, &files, endpoints).is_err());
    }
}
