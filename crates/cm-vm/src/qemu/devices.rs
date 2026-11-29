use cm_model::{
    DiskIdentity, DiskModel, GpuModel, HardwarePresentation, HardwareProfile, NicModel,
    UsbControllerModel,
};

use super::config::escape;
use crate::VmError;

pub(super) fn disk_identity(profile: &HardwareProfile) -> Option<DiskIdentity> {
    profile.presentation.as_ref()?;
    let mut disk = profile.disks.first()?.clone();
    disk.serial = disk.serial.chars().take(20).collect();
    disk.model = disk.model.chars().take(40).collect();
    disk.firmware = disk.firmware.chars().take(8).collect();
    Some(disk)
}

pub(super) fn root(
    presentation: Option<&HardwarePresentation>,
    serial: Option<&str>,
    identity: Option<&DiskIdentity>,
) -> Result<Vec<String>, VmError> {
    let disk = presentation.map(|hardware| hardware.disk);
    match disk {
        Some(DiskModel::NvmeIntel | DiskModel::NvmeRedHat) => {
            let identity = identity
                .ok_or_else(|| VmError::InvalidSpec("NVMe requires a root disk identity".into()))?;
            let serial = serial
                .ok_or_else(|| VmError::InvalidSpec("NVMe requires a root disk serial".into()))?;
            if identity.wwn.len() != 16
                || !identity.wwn.bytes().all(|byte| byte.is_ascii_hexdigit())
                || identity.model.is_empty()
                || identity.firmware.is_empty()
            {
                return Err(VmError::InvalidSpec(
                    "invalid NVMe root disk identity".into(),
                ));
            }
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

pub(super) fn nic(presentation: Option<&HardwarePresentation>, mac: &str) -> String {
    let (model, mode) = match presentation.map(|hardware| hardware.nic) {
        Some(NicModel::VirtioModern) => ("virtio-net-pci", ",disable-legacy=on"),
        Some(NicModel::VirtioTransitional) => ("virtio-net-pci", ",disable-legacy=off"),
        Some(NicModel::Vmxnet3) => ("vmxnet3", ""),
        None => ("virtio-net-pci", ""),
    };
    format!("{model},id=managed-net,netdev=managed,mac={mac},romfile={mode}")
}

pub(super) fn gpu(presentation: Option<&HardwarePresentation>) -> &'static str {
    match presentation.map(|hardware| hardware.gpu) {
        Some(GpuModel::Bochs) => "bochs-display,romfile=",
        _ => "virtio-gpu-pci",
    }
}

pub(super) fn usb(presentation: Option<&HardwarePresentation>) -> &'static str {
    match presentation.map(|hardware| hardware.usb) {
        Some(UsbControllerModel::NecXhci) => "nec-usb-xhci,id=xhci",
        _ => "qemu-xhci,id=xhci",
    }
}
