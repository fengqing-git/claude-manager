//! The catalog of real machines a profile can be built from.
//!
//! Every entry names parts that exist, with the vendor strings, model names, firmware
//! versions and PCI ids those parts actually report. Only the serial numbers, UUIDs and MAC
//! addresses are generated, each in the format its vendor uses, so a profile does not read as
//! a random pile of letters.

use std::sync::OnceLock;

use serde::Deserialize;

use super::HardwareArch;
use super::HardwareError;

const PRESETS: &str = include_str!("presets.json");

#[derive(Debug, Deserialize)]
struct CatalogFile {
    #[serde(rename = "x86_64")]
    x86_64: Vec<Preset>,
    aarch64: Vec<Preset>,
}

impl CatalogFile {
    fn check(&self) -> Result<(), HardwareError> {
        for (expected, presets) in [
            (HardwareArch::X86_64, &self.x86_64),
            (HardwareArch::Aarch64, &self.aarch64),
        ] {
            for preset in presets {
                if preset.arch != expected {
                    return Err(HardwareError::Catalog(format!(
                        "preset {} is listed under {expected} but declares {}",
                        preset.id, preset.arch
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Preset {
    pub id: String,
    pub label: String,
    pub arch: HardwareArch,
    pub cpu: CpuPreset,
    pub board: BoardPreset,
    pub bios: BiosPreset,
    pub system: SystemPreset,
    pub chassis: ChassisPreset,
    pub memory: Vec<MemoryPreset>,
    pub memory_summary: String,
    pub disk: DiskPreset,
    pub nic: NicPreset,
    pub gpu: GpuPreset,
    #[serde(default)]
    pub usb: Vec<UsbPreset>,
    #[serde(default)]
    pub tpm: Option<TpmPreset>,
    pub display: DisplayPreset,
    pub acpi: AcpiPreset,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CpuPreset {
    pub vendor: super::CpuVendor,
    pub brand: String,
    pub family: u16,
    pub family_code: u16,
    pub model: u16,
    pub stepping: u16,
    pub cores: u8,
    pub threads: u16,
    pub socket: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BoardPreset {
    pub manufacturer: String,
    pub product: String,
    pub version: String,
    pub serial_format: SerialFormat,
    pub asset_format: SerialFormat,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BiosPreset {
    pub vendor: String,
    pub version: String,
    pub release_date: String,
    pub smbios_version: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SystemPreset {
    pub manufacturer: String,
    pub product: String,
    pub version: String,
    pub sku: String,
    pub family: String,
    pub serial_format: SerialFormat,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChassisPreset {
    pub manufacturer: String,
    pub version: String,
    pub asset_format: SerialFormat,
    pub kind: u8,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MemoryPreset {
    pub bank: String,
    pub manufacturer: String,
    pub part_number: String,
    pub serial_format: SerialFormat,
    pub speed_mts: u16,
    pub size_mib: u32,
    pub kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DiskPreset {
    pub model: String,
    pub firmware: String,
    pub size_gib: u32,
    pub serial_format: SerialFormat,
    /// Leading hexadecimal digits of the World Wide Name, assigned to that vendor.
    pub wwn_prefix: String,
    pub bus: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct NicPreset {
    pub vendor: String,
    pub model: String,
    pub pci_vendor: u16,
    pub pci_device: u16,
    /// The vendor's own OUI, the first three octets of any MAC it ships.
    pub oui: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct GpuPreset {
    pub vendor: String,
    pub model: String,
    pub pci_vendor: u16,
    pub pci_device: u16,
    pub vbios: String,
    pub serial_format: SerialFormat,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UsbPreset {
    pub vendor_id: u16,
    pub product_id: u16,
    pub description: String,
    pub serial_format: SerialFormat,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TpmPreset {
    pub manufacturer: String,
    pub firmware_version: String,
    pub vendor_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DisplayPreset {
    pub manufacturer: String,
    pub product_id: u16,
    pub model: String,
    pub year: u16,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AcpiPreset {
    pub oem_id: String,
    pub oem_table_id: String,
    pub creator: String,
}

/// How a serial number looks. Each variant mirrors a real vendor's format closely enough that
/// the value passes the format check a support tool would apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SerialFormat {
    AsusBoard,
    DellTag,
    LenovoBoard,
    AppleSerial,
    AppleBoard,
    SamsungSsd,
    WdSsd,
    KioxiaSsd,
    SkHynixSsd,
    AppleSsd,
    SeagateHdd,
    Alnum10,
    Alnum12,
    Alnum15,
    Hex8,
    Hex12,
    Hex16,
}

/// One catalog entry as the settings UI lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PresetSummary {
    pub id: String,
    pub label: String,
    pub arch: HardwareArch,
    /// `CPU`, `mainboard`, `BIOS`, `memory`, `disk`, `GPU`, `display`, one line each.
    pub cpu: String,
    pub board: String,
    pub bios: String,
    pub memory: String,
    pub disk: String,
    pub gpu: String,
    pub display: String,
}

/// Every preset for `arch`, in catalog order.
pub fn preset_summaries(arch: HardwareArch) -> Result<Vec<PresetSummary>, HardwareError> {
    Ok(for_arch(arch)?
        .iter()
        .map(|preset| PresetSummary {
            id: preset.id.clone(),
            label: preset.label.clone(),
            arch: preset.arch,
            cpu: format!(
                "{} · {} cores / {} threads",
                preset.cpu.brand, preset.cpu.cores, preset.cpu.threads
            ),
            board: format!("{} {}", preset.board.manufacturer, preset.board.product),
            bios: format!("{} {}", preset.bios.vendor, preset.bios.version),
            memory: preset.memory_summary.clone(),
            disk: format!("{} {} GiB", preset.disk.model, preset.disk.size_gib),
            gpu: format!("{} {}", preset.gpu.vendor, preset.gpu.model),
            display: format!("{} {}", preset.display.model, preset.display.manufacturer),
        })
        .collect())
}

pub(super) fn for_arch(arch: HardwareArch) -> Result<&'static [Preset], HardwareError> {
    let catalog = catalog()?;
    Ok(match arch {
        HardwareArch::X86_64 => &catalog.x86_64,
        HardwareArch::Aarch64 => &catalog.aarch64,
    })
}

pub(super) fn find(id: &str) -> Result<Option<&'static Preset>, HardwareError> {
    let catalog = catalog()?;
    Ok(catalog
        .x86_64
        .iter()
        .chain(catalog.aarch64.iter())
        .find(|preset| preset.id == id))
}

pub(super) fn check_arch(preset: &Preset, arch: HardwareArch) -> Result<(), HardwareError> {
    if preset.arch == arch {
        Ok(())
    } else {
        Err(HardwareError::WrongArch {
            preset: preset.id.clone(),
            arch,
        })
    }
}

fn catalog() -> Result<&'static CatalogFile, HardwareError> {
    static CATALOG: OnceLock<Result<CatalogFile, String>> = OnceLock::new();
    match CATALOG.get_or_init(|| {
        let catalog: CatalogFile =
            serde_json::from_str(PRESETS).map_err(|error| error.to_string())?;
        catalog.check().map_err(|error| error.to_string())?;
        Ok(catalog)
    }) {
        Ok(catalog) => Ok(catalog),
        Err(message) => Err(HardwareError::Catalog(message.clone())),
    }
}

pub(super) fn require(id: &str, arch: HardwareArch) -> Result<&'static Preset, HardwareError> {
    let preset = find(id)?.ok_or_else(|| HardwareError::UnknownPreset(id.to_owned()))?;
    check_arch(preset, arch)?;
    Ok(preset)
}
