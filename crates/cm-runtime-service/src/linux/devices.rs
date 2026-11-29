#[cfg(any(windows, test))]
use std::io;

use cm_model::{DiskIdentity, DiskModel, HardwareArch, HardwarePresentation};
#[cfg(any(windows, test))]
use cm_model::{GpuModel, NicModel, UsbControllerModel};

pub(super) fn valid(
    presentation: Option<&HardwarePresentation>,
    identity: Option<&DiskIdentity>,
    serial: Option<&str>,
    arch: HardwareArch,
) -> bool {
    let (Some(presentation), Some(identity)) = (presentation, identity) else {
        return presentation.is_none() && identity.is_none();
    };
    let needs_wwn = matches!(
        presentation.disk,
        DiskModel::NvmeIntel | DiskModel::NvmeRedHat
    );
    presentation.validate(arch).is_ok()
        && text(&identity.model, 40)
        && text(&identity.firmware, 8)
        && serial == Some(identity.serial.as_str())
        && super::hardware::valid_disk_serial(&identity.serial)
        && (identity.wwn.is_empty() && !needs_wwn
            || identity.wwn.len() == 16
                && identity.wwn.bytes().all(|byte| byte.is_ascii_hexdigit()))
        && identity.size_gib > 0
        && matches!(identity.bus.as_str(), "nvme" | "sata" | "sas")
}

fn text(value: &str, maximum: usize) -> bool {
    !value.is_empty()
        && value.len() <= maximum
        && value.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

#[cfg(any(windows, test))]
pub(crate) fn root(
    presentation: Option<&HardwarePresentation>,
    serial: Option<&str>,
    identity: Option<&DiskIdentity>,
) -> io::Result<Vec<String>> {
    let disk = presentation.map(|hardware| hardware.disk);
    match disk {
        Some(DiskModel::NvmeIntel | DiskModel::NvmeRedHat) => {
            let identity = identity.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NVMe requires a root disk identity",
                )
            })?;
            let serial = serial.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NVMe requires a root disk serial",
                )
            })?;
            Ok(vec![
                format!(
                    "nvme,id=root-controller,serial={},model={},firmware-version={},use-intel-id={}",
                    escape(serial),
                    escape(&identity.model),
                    escape(&identity.firmware),
                    if disk == Some(DiskModel::NvmeIntel) {
                        "on"
                    } else {
                        "off"
                    },
                ),
                format!(
                    "nvme-ns,drive=root,bus=root-controller,nsid=1,bootindex=0,eui64=0x{}",
                    identity.wwn
                ),
            ])
        }
        _ => {
            let mut value = "virtio-blk-pci,drive=root,bootindex=0".to_owned();
            if let Some(serial) = serial {
                value.push_str(&format!(",serial={}", escape(serial)));
            }
            if disk == Some(DiskModel::VirtioModern) {
                value.push_str(",disable-legacy=on");
            } else if disk == Some(DiskModel::VirtioTransitional) {
                value.push_str(",disable-legacy=off");
            }
            Ok(vec![value])
        }
    }
}

#[cfg(any(windows, test))]
pub(crate) fn nic(presentation: Option<&HardwarePresentation>, mac: &str) -> String {
    let (model, mode) = match presentation.map(|hardware| hardware.nic) {
        Some(NicModel::VirtioModern) => ("virtio-net-pci", ",disable-legacy=on"),
        Some(NicModel::VirtioTransitional) => ("virtio-net-pci", ",disable-legacy=off"),
        Some(NicModel::Vmxnet3) => ("vmxnet3", ""),
        None => ("virtio-net-pci", ""),
    };
    format!("{model},id=managed-net,netdev=managed,mac={mac},romfile={mode}")
}

#[cfg(any(windows, test))]
pub(crate) fn gpu(presentation: Option<&HardwarePresentation>) -> &'static str {
    match presentation.map(|hardware| hardware.gpu) {
        Some(GpuModel::Bochs) => "bochs-display,romfile=",
        _ => "virtio-gpu-pci",
    }
}

#[cfg(any(windows, test))]
pub(crate) fn usb(presentation: Option<&HardwarePresentation>) -> &'static str {
    match presentation.map(|hardware| hardware.usb) {
        Some(UsbControllerModel::NecXhci) => "nec-usb-xhci,id=xhci",
        _ => "qemu-xhci,id=xhci",
    }
}

#[cfg(any(windows, test))]
fn escape(value: &str) -> String {
    value.replace(',', ",,")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use cm_model::ArmCpuModel;

    fn presentation() -> HardwarePresentation {
        HardwarePresentation {
            arm_cpu: Some(ArmCpuModel::FirestormM1Max),
            chassis_type: None,
            nic: NicModel::Vmxnet3,
            disk: DiskModel::NvmeIntel,
            gpu: GpuModel::Bochs,
            usb: UsbControllerModel::NecXhci,
        }
    }

    fn identity() -> DiskIdentity {
        DiskIdentity {
            model: "Example, NVMe".into(),
            serial: "SSD-1234".into(),
            wwn: "5001abcdef012345".into(),
            firmware: "F,01".into(),
            size_gib: 512,
            bus: "nvme".into(),
        }
    }

    #[test]
    fn legacy_guests_keep_their_original_controllers() {
        assert!(valid(None, None, None, HardwareArch::Aarch64));
        assert_eq!(
            root(None, Some("SSD-1234"), None).unwrap(),
            ["virtio-blk-pci,drive=root,bootindex=0,serial=SSD-1234"]
        );
        assert_eq!(
            nic(None, "02:00:00:00:00:01"),
            "virtio-net-pci,id=managed-net,netdev=managed,mac=02:00:00:00:00:01,romfile="
        );
        assert_eq!(gpu(None), "virtio-gpu-pci");
        assert_eq!(usb(None), "qemu-xhci,id=xhci");
    }

    #[test]
    fn new_devices_have_fixed_ids_and_escape_their_identity_strings() {
        let hardware = presentation();
        let identity = identity();
        assert!(valid(
            Some(&hardware),
            Some(&identity),
            Some("SSD-1234"),
            HardwareArch::Aarch64
        ));
        assert_eq!(
            root(Some(&hardware), Some("SSD-1234"), Some(&identity)).unwrap(),
            [
                "nvme,id=root-controller,serial=SSD-1234,model=Example,, NVMe,firmware-version=F,,01,use-intel-id=on",
                "nvme-ns,drive=root,bus=root-controller,nsid=1,bootindex=0,eui64=0x5001abcdef012345",
            ]
        );
        assert_eq!(
            nic(Some(&hardware), "02:00:00:00:00:01"),
            "vmxnet3,id=managed-net,netdev=managed,mac=02:00:00:00:00:01,romfile="
        );
        assert_eq!(gpu(Some(&hardware)), "bochs-display,romfile=");
        assert_eq!(usb(Some(&hardware)), "nec-usb-xhci,id=xhci");
    }

    #[test]
    fn partial_unknown_architecture_and_unbounded_identities_are_refused() {
        let hardware = presentation();
        let original = identity();
        assert!(!valid(
            Some(&hardware),
            None,
            Some("SSD-1234"),
            HardwareArch::Aarch64
        ));
        assert!(!valid(
            None,
            Some(&original),
            Some("SSD-1234"),
            HardwareArch::Aarch64
        ));
        assert!(!valid(
            Some(&hardware),
            Some(&original),
            Some("SSD-1234"),
            HardwareArch::X86_64
        ));
        assert!(!valid(
            Some(&hardware),
            Some(&original),
            Some("DIFFERENT"),
            HardwareArch::Aarch64
        ));
        for (field, value) in [
            ("model", "M".repeat(41)),
            ("model", "model\n".into()),
            ("firmware", "F".repeat(9)),
            ("wwn", "5001,bootindex=9".into()),
            ("wwn", "".into()),
        ] {
            let mut identity = original.clone();
            match field {
                "model" => identity.model = value,
                "firmware" => identity.firmware = value,
                _ => identity.wwn = value,
            }
            assert!(
                !valid(
                    Some(&hardware),
                    Some(&identity),
                    Some("SSD-1234"),
                    HardwareArch::Aarch64
                ),
                "{field}"
            );
        }
    }

    #[test]
    fn virtio_modes_are_explicit_and_leave_the_managed_nic_name_fixed() {
        let mut hardware = presentation();
        hardware.nic = NicModel::VirtioModern;
        hardware.disk = DiskModel::VirtioModern;
        assert!(nic(Some(&hardware), "02:00:00:00:00:01").ends_with("romfile=,disable-legacy=on"));
        assert_eq!(
            root(Some(&hardware), Some("SSD-1234"), None).unwrap(),
            ["virtio-blk-pci,drive=root,bootindex=0,serial=SSD-1234,disable-legacy=on"]
        );
        hardware.nic = NicModel::VirtioTransitional;
        assert!(nic(Some(&hardware), "02:00:00:00:00:01").ends_with("romfile=,disable-legacy=off"));
        hardware.disk = DiskModel::NvmeRedHat;
        assert!(
            root(Some(&hardware), Some("SSD-1234"), Some(&identity())).unwrap()[0]
                .ends_with("use-intel-id=off")
        );
    }
}
