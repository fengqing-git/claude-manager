//! The parts a profile describes: what each one claims about itself.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::profile::{HardwareError, field};

/// The required identity schema; optional presentation settings preserve older profiles.
pub const PROFILE_VERSION: u8 = 1;
/// The instruction set the profile has to fit. A profile never mixes the two: an Apple
/// Silicon machine with an AM5 mainboard is a fingerprint check that fires on the first look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum HardwareArch {
    #[serde(rename = "x86_64")]
    X86_64,
    #[serde(rename = "aarch64")]
    Aarch64,
}

impl HardwareArch {
    /// The architecture of the VM this build runs.
    pub const fn host() -> Self {
        if cfg!(target_arch = "aarch64") {
            Self::Aarch64
        } else {
            Self::X86_64
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }
}

impl fmt::Display for HardwareArch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for HardwareArch {
    type Err = HardwareError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "x86_64" => Ok(Self::X86_64),
            "aarch64" => Ok(Self::Aarch64),
            _ => Err(field("arch", "must be x86_64 or aarch64")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum CpuVendor {
    Intel,
    Amd,
    Apple,
}

impl CpuVendor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Intel => "intel",
            Self::Amd => "amd",
            Self::Apple => "apple",
        }
    }
}

/// What `dmidecode` calls the processor: the vendor string, the brand string and the CPUID
/// family/model/stepping a real part of that model reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CpuIdentity {
    pub vendor: CpuVendor,
    /// The brand string, such as `AMD Ryzen 7 7800X3D 8-Core Processor`.
    pub brand: String,
    /// CPUID family, as reported in hexadecimal by `dmidecode`.
    pub family: u16,
    /// SMBIOS processor family code, such as 198 for Core i7 or 107 for Zen.
    pub family_code: u16,
    pub model: u16,
    pub stepping: u16,
    pub cores: u8,
    pub threads: u16,
    /// The socket the mainboard carries, such as `AM5` or `LGA1700`. Empty on soldered parts.
    pub socket: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BoardIdentity {
    pub manufacturer: String,
    pub product: String,
    pub version: String,
    pub serial: String,
    pub asset_tag: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BiosIdentity {
    pub vendor: String,
    pub version: String,
    /// `MM/DD/YYYY`, the format SMBIOS stores.
    pub release_date: String,
    /// The SMBIOS spec version the firmware claims, such as `3.5`.
    pub smbios_version: String,
    pub uefi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SystemIdentity {
    pub manufacturer: String,
    pub product: String,
    pub version: String,
    pub serial: String,
    /// The `System UUID` / product UUID every licensing check reads.
    pub uuid: Uuid,
    pub sku: String,
    pub family: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChassisIdentity {
    pub manufacturer: String,
    pub version: String,
    pub serial: String,
    pub asset_tag: String,
    /// SMBIOS chassis type: 3 desktop, 10 notebook, 35 mini PC.
    pub kind: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MemoryModule {
    /// Where the module sits, such as `P0 CHANNEL A`.
    pub bank: String,
    pub manufacturer: String,
    pub part_number: String,
    pub serial: String,
    pub speed_mts: u16,
    pub size_mib: u32,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskIdentity {
    pub model: String,
    pub serial: String,
    /// World Wide Name, 16 hexadecimal digits; empty when the drive has none.
    pub wwn: String,
    pub firmware: String,
    pub size_gib: u32,
    /// `nvme`, `sata` or `sas`.
    pub bus: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NicIdentity {
    pub vendor: String,
    pub model: String,
    /// `aa:bb:cc:dd:ee:ff`, the first three octets being the vendor's real assignment.
    pub mac: String,
    pub pci_vendor: u16,
    pub pci_device: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GpuIdentity {
    pub vendor: String,
    pub model: String,
    pub serial: String,
    pub uuid: Uuid,
    /// The VBIOS version string, such as `95.04.3C.00.B1`.
    pub vbios: String,
    pub pci_vendor: u16,
    pub pci_device: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UsbDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub description: String,
    pub serial: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TpmIdentity {
    /// The four-character manufacturer id, such as `IFX`.
    pub manufacturer: String,
    pub firmware_version: String,
    /// Eight hexadecimal digits, SMBIOS type 43's vendor id.
    pub vendor_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DisplayIdentity {
    /// The three-letter PNP id from the EDID, such as `DEL` or `AOC`.
    pub manufacturer: String,
    pub product_id: u16,
    pub serial: u32,
    pub model: String,
    pub year: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AcpiIdentity {
    /// Six characters, the OEM id in every ACPI table header.
    pub oem_id: String,
    pub oem_table_id: String,
    pub creator: String,
}
