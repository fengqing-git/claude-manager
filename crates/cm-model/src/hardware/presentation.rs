use serde::{Deserialize, Serialize};

use super::HardwareArch;
use super::profile::{HardwareError, field};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HardwarePresentation {
    pub arm_cpu: Option<ArmCpuModel>,
    pub nic: NicModel,
    pub disk: DiskModel,
    pub gpu: GpuModel,
    pub usb: UsbControllerModel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chassis_type: Option<u8>,
}

impl HardwarePresentation {
    pub fn validate(&self, arch: HardwareArch) -> Result<(), HardwareError> {
        if self
            .chassis_type
            .is_some_and(|kind| !(1..=36).contains(&kind))
        {
            return Err(field(
                "presentation.chassisType",
                "must be a SMBIOS chassis type",
            ));
        }
        match (arch, self.arm_cpu) {
            (HardwareArch::Aarch64, Some(_)) | (HardwareArch::X86_64, None) => Ok(()),
            _ => Err(field(
                "presentation.armCpu",
                "must match the guest architecture",
            )),
        }
    }

    /// Encodes a bounded type 3 table for QEMU's standard binary SMBIOS input.
    pub fn chassis_table(&self, smbios: &[String]) -> Result<Option<Vec<u8>>, HardwareError> {
        self.chassis_type
            .map(|kind| super::chassis::table(smbios, kind))
            .transpose()
    }

    pub(super) fn align_cpu(&mut self, brand: &str, seed: &[u8; 32]) -> Result<(), HardwareError> {
        if let Some(current) = self.arm_cpu {
            let supported = ArmCpuModel::for_brand(brand)
                .ok_or_else(|| field("cpu.brand", "has no supported ARM CPU model"))?;
            if !supported.contains(&current) {
                let mut chooser = super::stream::Stream::new(seed, "presentation-cpu-edit");
                self.arm_cpu = Some(supported[chooser.below(supported.len() as u32) as usize]);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ArmCpuModel {
    IcestormM1Max,
    FirestormM1Max,
    BlizzardM2,
    AvalancheM2,
    BlizzardM2Max,
    AvalancheM2Max,
}

impl ArmCpuModel {
    pub const fn midr(self) -> u64 {
        match self {
            Self::IcestormM1Max => 0x610f_0280,
            Self::FirestormM1Max => 0x610f_0290,
            Self::BlizzardM2 => 0x610f_0320,
            Self::AvalancheM2 => 0x610f_0330,
            Self::BlizzardM2Max => 0x610f_0380,
            Self::AvalancheM2Max => 0x610f_0390,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::IcestormM1Max => "Icestorm-M1-Max",
            Self::FirestormM1Max => "Firestorm-M1-Max",
            Self::BlizzardM2 => "Blizzard-M2",
            Self::AvalancheM2 => "Avalanche-M2",
            Self::BlizzardM2Max => "Blizzard-M2-Max",
            Self::AvalancheM2Max => "Avalanche-M2-Max",
        }
    }

    pub(super) fn for_brand(brand: &str) -> Option<&'static [Self]> {
        match brand {
            "Apple M1 Max" => Some(&[Self::IcestormM1Max, Self::FirestormM1Max]),
            "Apple M2" => Some(&[Self::BlizzardM2, Self::AvalancheM2]),
            "Apple M2 Max" => Some(&[Self::BlizzardM2Max, Self::AvalancheM2Max]),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum NicModel {
    VirtioTransitional,
    VirtioModern,
    Vmxnet3,
}

impl NicModel {
    pub const fn name(self) -> &'static str {
        match self {
            Self::VirtioTransitional => "VirtIO Ethernet (transitional)",
            Self::VirtioModern => "VirtIO Ethernet (modern)",
            Self::Vmxnet3 => "VMware VMXNET3",
        }
    }

    pub const fn pci_id(self) -> (u16, u16) {
        match self {
            Self::VirtioTransitional => (0x1af4, 0x1000),
            Self::VirtioModern => (0x1af4, 0x1041),
            Self::Vmxnet3 => (0x15ad, 0x07b0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DiskModel {
    VirtioTransitional,
    VirtioModern,
    NvmeIntel,
    NvmeRedHat,
}

impl DiskModel {
    pub const fn name(self) -> &'static str {
        match self {
            Self::VirtioTransitional => "VirtIO block (transitional)",
            Self::VirtioModern => "VirtIO block (modern)",
            Self::NvmeIntel => "NVMe (Intel controller)",
            Self::NvmeRedHat => "NVMe (Red Hat controller)",
        }
    }

    pub const fn is_nvme(self) -> bool {
        matches!(self, Self::NvmeIntel | Self::NvmeRedHat)
    }

    pub const fn pci_id(self) -> (u16, u16) {
        match self {
            Self::VirtioTransitional => (0x1af4, 0x1001),
            Self::VirtioModern => (0x1af4, 0x1042),
            Self::NvmeIntel => (0x8086, 0x5845),
            Self::NvmeRedHat => (0x1b36, 0x0010),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum GpuModel {
    Virtio,
    Bochs,
}

impl GpuModel {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Virtio => "VirtIO GPU",
            Self::Bochs => "Bochs display",
        }
    }

    pub const fn pci_id(self) -> (u16, u16) {
        match self {
            Self::Virtio => (0x1af4, 0x1050),
            Self::Bochs => (0x1234, 0x1111),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum UsbControllerModel {
    QemuXhci,
    NecXhci,
}

impl UsbControllerModel {
    pub const fn name(self) -> &'static str {
        match self {
            Self::QemuXhci => "QEMU xHCI",
            Self::NecXhci => "NEC uPD720200 xHCI",
        }
    }

    pub const fn pci_id(self) -> (u16, u16) {
        match self {
            Self::QemuXhci => (0x1b36, 0x000d),
            Self::NecXhci => (0x1033, 0x0194),
        }
    }
}
