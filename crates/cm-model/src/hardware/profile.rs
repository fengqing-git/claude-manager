//! The profile itself, its validation, and the edits a client may apply.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::catalog;
use super::generate;
use super::identity::{
    AcpiIdentity, BiosIdentity, BoardIdentity, ChassisIdentity, CpuIdentity, DiskIdentity,
    DisplayIdentity, GpuIdentity, HardwareArch, MemoryModule, NicIdentity, PROFILE_VERSION,
    SystemIdentity, TpmIdentity, UsbDevice,
};
use super::presentation::HardwarePresentation;

/// The computer the account is actually running on, as the platform reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostIdentity {
    /// The marketing name, such as `MacBook Pro`.
    pub model_name: String,
    /// The model identifier, such as `Mac17,8`.
    pub model_id: String,
    /// The chip, such as `Apple M5 Pro`.
    pub chip: String,
    /// The firmware version the Mac reports, such as `20457.41.3`.
    pub firmware: String,
}

/// Everything a VM tells Linux about the machine it runs on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub version: u8,
    pub arch: HardwareArch,
    /// The catalog entry this profile was built from.
    pub preset: String,
    /// Human-readable name of the preset, kept with the profile so a client needs no catalog.
    pub preset_label: String,
    pub cpu: CpuIdentity,
    pub board: BoardIdentity,
    pub bios: BiosIdentity,
    pub system: SystemIdentity,
    pub chassis: ChassisIdentity,
    /// Empty when the memory is soldered and firmware reports no module.
    pub memory: Vec<MemoryModule>,
    /// What the UI shows for memory, soldered or not.
    pub memory_summary: String,
    pub disks: Vec<DiskIdentity>,
    pub nic: NicIdentity,
    pub gpu: GpuIdentity,
    pub usb: Vec<UsbDevice>,
    pub tpm: Option<TpmIdentity>,
    pub display: DisplayIdentity,
    pub acpi: AcpiIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub presentation: Option<HardwarePresentation>,
}

/// What a client may change. Absent fields keep their value; the result is validated as a
/// whole, so a hand-edited serial can never smuggle in a control character.
///
/// The card's MAC address is deliberately absent: the account's seed pins it in the guest's
/// network configuration, so it stays for the account's lifetime.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct HardwareEdit {
    /// Another catalog entry for the same architecture; regenerates every generated value.
    #[cfg_attr(feature = "ts", ts(optional))]
    pub preset: Option<String>,
    /// New serials and identifiers for the current preset.
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reseed: Option<bool>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cpu_brand: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub board_serial: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub board_asset_tag: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub bios_version: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub bios_release_date: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub system_serial: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub system_sku: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub system_uuid: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chassis_serial: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub disk_serial: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub disk_wwn: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub gpu_serial: Option<String>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub gpu_uuid: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HardwareError {
    #[error("unknown hardware preset {0:?}")]
    UnknownPreset(String),
    #[error("preset {preset:?} is not built for {arch}")]
    WrongArch { preset: String, arch: HardwareArch },
    #[error("{field} is invalid: {reason}")]
    Field {
        field: &'static str,
        reason: &'static str,
    },
    #[error("the hardware catalog is invalid: {0}")]
    Catalog(String),
}

/// The address every account derived from its id before profiles existed. The seed already
/// written for those accounts matches this address, so it is kept as their profile's MAC.
pub fn legacy_mac(instance_id: &str) -> String {
    let digest = Sha256::digest(instance_id.as_bytes());
    let mut octets = [0u8; 6];
    octets.copy_from_slice(&digest[..6]);
    octets[0] = (octets[0] & 0b1111_1100) | 0b0000_0010;
    let [a, b, c, d, e, f] = octets;
    format!("{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
}

impl Default for HardwareProfile {
    /// A fixed profile for fixtures. Real accounts always get a freshly generated one.
    fn default() -> Self {
        Self::generate(HardwareArch::host(), [0x33; 32], &[])
            .expect("the bundled catalog always builds a profile")
    }
}

impl HardwareProfile {
    /// The shape this build writes; profiles of another version are rejected.
    pub const VERSION: u8 = PROFILE_VERSION;

    /// A new profile for a freshly created account. `taken` holds the presets other accounts
    /// already use, so accounts look different from each other as long as the catalog lasts.
    pub fn generate(
        arch: HardwareArch,
        seed: [u8; 32],
        taken: &[String],
    ) -> Result<Self, HardwareError> {
        generate::generate(arch, &seed, taken, None)
    }

    /// A profile for a guest that was given `memory_mib`: the machine and its memory modules
    /// are chosen together, so the firmware tables never contradict the memory the guest has.
    pub fn generate_for(
        arch: HardwareArch,
        seed: [u8; 32],
        taken: &[String],
        memory_mib: u32,
    ) -> Result<Self, HardwareError> {
        let mut profile = generate::generate(arch, &seed, taken, Some(memory_mib))?;
        profile.fit_memory(memory_mib, seed);
        profile.validate()?;
        Ok(profile)
    }

    /// Chooses a fixed device set for a newly created VM. Older profiles stay unmodified.
    pub fn generate_new(
        arch: HardwareArch,
        seed: [u8; 32],
        existing: &[HardwareProfile],
        memory_mib: u32,
    ) -> Result<Self, HardwareError> {
        super::allocation::generate_new(arch, &seed, existing, memory_mib)
    }

    /// Applies a client edit. `seed` feeds anything that has to be regenerated.
    pub fn edited(&self, edit: &HardwareEdit, seed: [u8; 32]) -> Result<Self, HardwareError> {
        generate::edit(self, edit, &seed)
    }

    /// Makes the memory the profile describes match the machine's actual RAM.
    ///
    /// QEMU builds its memory tables from the RAM it was given, so a profile claiming a
    /// 32 GiB kit on a 4 GiB guest contradicts the firmware it is written into. Soldered
    /// machines (Apple, thin laptops) report no modules at all, which is what the catalog
    /// entries with an empty module list already say.
    pub fn fit_memory(&mut self, memory_mib: u32, seed: [u8; 32]) {
        let gigabytes = f64::from(memory_mib) / 1024.0;
        // Whether the machine has sockets is a property of the model, not of what the last
        // call left behind.
        let preset = catalog::find(&self.preset).ok().flatten();
        let modules = preset.map_or(&[][..], |preset| preset.memory.as_slice());
        let soldered = modules.is_empty();
        let kind = if self.arch == HardwareArch::Aarch64 {
            "LPDDR5"
        } else if let Some(module) = modules.first() {
            module.kind.as_str()
        } else if self.memory_summary.contains("DDR5") {
            "DDR5"
        } else {
            "DDR4"
        };
        if soldered {
            let speed = if kind == "LPDDR5" { 6400 } else { 5600 };
            self.memory.clear();
            self.memory_summary = format!(
                "{gigabytes} GB unified {kind}-{speed}",
                gigabytes = gigabytes_text(gigabytes),
            );
            return;
        }
        match module_for(memory_mib, kind) {
            Some((part, speed)) => {
                let mut stream = super::stream::Stream::new(&seed, "memory-fit");
                self.memory = vec![MemoryModule {
                    bank: "P0 CHANNEL A".to_owned(),
                    manufacturer: "Kingston".to_owned(),
                    part_number: part.to_owned(),
                    serial: stream.hex(8),
                    speed_mts: speed,
                    size_mib: memory_mib,
                    kind: kind.to_owned(),
                }];
                self.memory_summary = format!(
                    "1 × {gigabytes} GB {kind}-{speed} · Kingston",
                    gigabytes = gigabytes_text(gigabytes),
                );
            }
            None => {
                // No single module has that capacity: say the size and describe no module
                // rather than claim a part number that does not exist.
                self.memory.clear();
                self.memory_summary = format!(
                    "{gigabytes} GB {kind}",
                    gigabytes = gigabytes_text(gigabytes)
                );
            }
        }
    }

    /// Keeps legacy profile generation aligned with the Mac's reference identity.
    /// This changes DMI strings, not the CPU's execution features or ARM model register.
    pub fn adopt_host(&mut self, host: &HostIdentity) -> Result<(), HardwareError> {
        text("host.modelId", &host.model_id, 32)?;
        label("host.modelName", &host.model_name, 48)?;
        text("host.chip", &host.chip, 64)?;
        text("host.firmware", &host.firmware, 32)?;
        if !host.model_id.starts_with("Mac") && !host.model_id.starts_with("iMac") {
            return Err(field(
                "host.modelId",
                "does not look like an Apple model id",
            ));
        }
        if !host.chip.starts_with("Apple M") {
            return Err(field("host.chip", "does not look like an Apple chip"));
        }
        self.system.manufacturer = "Apple Inc.".to_owned();
        self.system.product.clone_from(&host.model_id);
        self.system.version = "1.0".to_owned();
        self.system.family.clone_from(&host.model_name);
        self.system.sku = host.model_name.replace(' ', "");
        self.board.manufacturer = "Apple Inc.".to_owned();
        self.board.product.clone_from(&host.model_id);
        self.chassis.manufacturer = "Apple Inc.".to_owned();
        self.chassis.version.clone_from(&host.model_name);
        self.chassis.kind = chassis_kind(&host.model_name);
        self.bios.vendor = "Apple Inc.".to_owned();
        self.bios.version.clone_from(&host.firmware);
        self.cpu.vendor = super::identity::CpuVendor::Apple;
        self.cpu.brand.clone_from(&host.chip);
        self.cpu.family_code = 0x101; // ARMv8
        self.preset_label = format!("{} ({}) · {}", host.model_name, host.model_id, host.chip);
        self.validate()
    }

    /// The MAC address, parsed; validation has already run when a profile is stored.
    pub fn mac_octets(&self) -> Option<[u8; 6]> {
        parse_mac(&self.nic.mac).ok()
    }

    pub fn validate(&self) -> Result<(), HardwareError> {
        if let Some(presentation) = &self.presentation {
            presentation.validate(self.arch)?;
            if let Some(kind) = presentation.chassis_type {
                if kind != self.chassis.kind {
                    return Err(field(
                        "presentation.chassisType",
                        "must match the machine enclosure",
                    ));
                }
                if let Some(cpu) = presentation.arm_cpu
                    && !super::presentation::ArmCpuModel::for_brand(&self.cpu.brand)
                        .is_some_and(|supported| supported.contains(&cpu))
                {
                    return Err(field("cpu.brand", "must match the ARM CPU model"));
                }
            }
        }
        if self.version != PROFILE_VERSION {
            return Err(field(
                "version",
                "is not the profile version this build writes",
            ));
        }
        let preset = catalog::find(&self.preset)?
            .ok_or_else(|| HardwareError::UnknownPreset(self.preset.clone()))?;
        catalog::check_arch(preset, self.arch)?;
        label("presetLabel", &self.preset_label, 96)?;
        check_cpu(&self.cpu)?;
        check_board(&self.board)?;
        bios_rules(&self.bios)?;
        text("system.manufacturer", &self.system.manufacturer, 64)?;
        text("system.product", &self.system.product, 64)?;
        text("system.version", &self.system.version, 48)?;
        text("system.serial", &self.system.serial, 48)?;
        text("system.sku", &self.system.sku, 48)?;
        text("system.family", &self.system.family, 48)?;
        text("chassis.manufacturer", &self.chassis.manufacturer, 64)?;
        text("chassis.version", &self.chassis.version, 48)?;
        text("chassis.serial", &self.chassis.serial, 48)?;
        text("chassis.assetTag", &self.chassis.asset_tag, 48)?;
        if !(1..=36).contains(&self.chassis.kind) {
            return Err(field("chassis.kind", "must be a SMBIOS chassis type"));
        }
        if self.memory.len() > 8 {
            return Err(field("memory", "has more than 8 modules"));
        }
        for module in &self.memory {
            text("memory.bank", &module.bank, 32)?;
            text("memory.manufacturer", &module.manufacturer, 48)?;
            text("memory.partNumber", &module.part_number, 32)?;
            text("memory.serial", &module.serial, 32)?;
            text("memory.kind", &module.kind, 16)?;
            if !(1333..=12800).contains(&module.speed_mts) {
                return Err(field("memory.speedMts", "is outside 1333-12800 MT/s"));
            }
            if !(512..=262_144).contains(&module.size_mib) {
                return Err(field("memory.sizeMib", "is outside 512 MiB-256 GiB"));
            }
        }
        label("memorySummary", &self.memory_summary, 64)?;
        if self.disks.is_empty() || self.disks.len() > 4 {
            return Err(field("disks", "must hold one to four drives"));
        }
        let nvme = self
            .presentation
            .as_ref()
            .is_some_and(|item| item.disk.is_nvme());
        for disk in &self.disks {
            text("disk.model", &disk.model, if nvme { 40 } else { 48 })?;
            text("disk.serial", &disk.serial, 32)?;
            if disk.serial.is_empty()
                || !disk.serial.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b' ')
                })
            {
                return Err(field(
                    "disk.serial",
                    "must contain only ASCII letters, digits, spaces, '.', '_' or '-'",
                ));
            }
            text("disk.firmware", &disk.firmware, if nvme { 8 } else { 16 })?;
            if (nvme || !disk.wwn.is_empty()) && !is_hex(&disk.wwn, 16) {
                return Err(field("disk.wwn", "must be 16 hexadecimal digits"));
            }
            if disk.size_gib == 0 {
                return Err(field("disk.sizeGib", "must be at least 1 GiB"));
            }
            if !matches!(disk.bus.as_str(), "nvme" | "sata" | "sas") {
                return Err(field("disk.bus", "must be nvme, sata or sas"));
            }
        }
        text("nic.vendor", &self.nic.vendor, 48)?;
        text("nic.model", &self.nic.model, 48)?;
        parse_mac(&self.nic.mac)?;
        text("gpu.vendor", &self.gpu.vendor, 48)?;
        text("gpu.model", &self.gpu.model, 64)?;
        text("gpu.serial", &self.gpu.serial, 32)?;
        text("gpu.vbios", &self.gpu.vbios, 16)?;
        if self.usb.len() > 4 {
            return Err(field("usb", "has more than 4 devices"));
        }
        for device in &self.usb {
            text("usb.description", &device.description, 48)?;
            text("usb.serial", &device.serial, 32)?;
        }
        if let Some(tpm) = &self.tpm {
            text("tpm.manufacturer", &tpm.manufacturer, 8)?;
            text("tpm.firmwareVersion", &tpm.firmware_version, 24)?;
            if !is_hex(&tpm.vendor_id, 8) {
                return Err(field("tpm.vendorId", "must be 8 hexadecimal digits"));
            }
        }
        if self.display.manufacturer.len() != 3
            || !self
                .display
                .manufacturer
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return Err(field(
                "display.manufacturer",
                "must be a three-letter PNP id",
            ));
        }
        text("display.model", &self.display.model, 48)?;
        if !(1990..=2100).contains(&self.display.year) {
            return Err(field("display.year", "is not a plausible model year"));
        }
        if self.acpi.oem_id.len() != 6
            || self
                .acpi
                .oem_id
                .bytes()
                .any(|byte| !(0x20..=0x7e).contains(&byte))
        {
            return Err(field("acpi.oemId", "must be 6 printable ASCII characters"));
        }
        text("acpi.oemTableId", &self.acpi.oem_table_id, 8)?;
        text("acpi.creator", &self.acpi.creator, 8)?;
        Ok(())
    }
}

/// One real module of exactly `size_mib`, with the speed that part runs at.
fn module_for(size_mib: u32, kind: &str) -> Option<(&'static str, u16)> {
    match (kind, size_mib) {
        ("DDR4", 2048) => Some(("KVR26N19S6/2", 2666)),
        ("DDR4", 4096) => Some(("KVR32N22S6/4", 3200)),
        ("DDR4", 8192) => Some(("KVR32N22S8/8", 3200)),
        ("DDR4", 16_384) => Some(("KVR32N22D8/16", 3200)),
        ("DDR4", 32_768) => Some(("KVR32N22D8/32", 3200)),
        ("DDR5", 8192) => Some(("KVR56U46BS6-8", 5600)),
        ("DDR5", 16_384) => Some(("KVR56U46BS8-16", 5600)),
        ("DDR5", 24_576) => Some(("KVR56U46BS8-24", 5600)),
        ("DDR5", 32_768) => Some(("KVR56U46BD8-32", 5600)),
        ("DDR5", 49_152) => Some(("KVR56U46BD8-48", 5600)),
        ("DDR5", 65_536) => Some(("KVR56U46BD8-64", 5600)),
        _ => None,
    }
}

/// `4` rather than `4.0`, `1.5` when it is not a whole number of gigabytes.
fn gigabytes_text(gigabytes: f64) -> String {
    if (gigabytes - gigabytes.round()).abs() < f64::EPSILON {
        format!("{}", gigabytes.round() as u64)
    } else {
        format!("{gigabytes:.1}")
    }
}

/// The SMBIOS enclosure type that matches an Apple marketing name.
fn chassis_kind(name: &str) -> u8 {
    if name.contains("Book") {
        10
    } else if name.contains("mini") || name.contains("Studio") {
        35
    } else if name.contains("iMac") {
        13
    } else if name.contains("Mac Pro") {
        6
    } else {
        3
    }
}

fn check_cpu(cpu: &CpuIdentity) -> Result<(), HardwareError> {
    text("cpu.brand", &cpu.brand, 64)?;
    text("cpu.socket", &cpu.socket, 24)?;
    if cpu.family_code == 0 || cpu.family_code > 0x400 {
        return Err(field("cpu.familyCode", "must be a SMBIOS processor family"));
    }
    if cpu.family > 0xff || cpu.model > 0xff || cpu.stepping > 0xff {
        return Err(field("cpu.model", "does not fit a CPUID leaf"));
    }
    if cpu.cores == 0 || cpu.threads == 0 || cpu.threads < u16::from(cpu.cores) {
        return Err(field(
            "cpu.cores",
            "must be 1 or more, with at least as many threads",
        ));
    }
    Ok(())
}

fn check_board(board: &BoardIdentity) -> Result<(), HardwareError> {
    text("board.manufacturer", &board.manufacturer, 64)?;
    text("board.product", &board.product, 64)?;
    text("board.version", &board.version, 48)?;
    text("board.serial", &board.serial, 48)?;
    text("board.assetTag", &board.asset_tag, 48)
}

fn bios_rules(bios: &BiosIdentity) -> Result<(), HardwareError> {
    text("bios.vendor", &bios.vendor, 64)?;
    text("bios.version", &bios.version, 32)?;
    if !is_smbios_date(&bios.release_date) {
        return Err(field("bios.releaseDate", "must be a MM/DD/YYYY date"));
    }
    let version = &bios.smbios_version;
    let mut parts = version.split('.');
    let major = parts.next().and_then(|part| part.parse::<u8>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u8>().ok());
    if parts.next().is_some() || major.is_none() || minor.is_none() || version.len() > 8 {
        return Err(field("bios.smbiosVersion", "must look like 3.5"));
    }
    Ok(())
}

pub(crate) fn text(name: &'static str, value: &str, max: usize) -> Result<(), HardwareError> {
    if value.is_empty() || value.len() > max {
        return Err(field(name, "must be 1 to the maximum number of characters"));
    }
    // Commas are doubled when the value reaches the QEMU command line, so a vendor string
    // such as "Micro-Star International Co., Ltd." stays readable here.
    if value.bytes().any(|byte| !(0x20..=0x7e).contains(&byte)) {
        return Err(field(name, "must be printable ASCII"));
    }
    Ok(())
}

pub(crate) fn label(name: &'static str, value: &str, max: usize) -> Result<(), HardwareError> {
    if value.is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(field(name, "must be 1 to the maximum number of characters"));
    }
    Ok(())
}

pub(crate) fn parse_mac(value: &str) -> Result<[u8; 6], HardwareError> {
    let mut octets = [0u8; 6];
    let mut parts = value.split(':');
    for octet in &mut octets {
        let part = parts
            .next()
            .ok_or_else(|| field("nic.mac", "must hold six hexadecimal octets"))?;
        if part.len() != 2 {
            return Err(field("nic.mac", "must hold six hexadecimal octets"));
        }
        *octet = u8::from_str_radix(part, 16)
            .map_err(|_| field("nic.mac", "must hold six hexadecimal octets"))?;
    }
    if parts.next().is_some() {
        return Err(field("nic.mac", "must hold six hexadecimal octets"));
    }
    // Accounts created before profiles existed keep the locally administered address their
    // seed already matches, so only the multicast bit is refused.
    if octets == [0; 6] || octets[0] & 0b1 != 0 {
        return Err(field("nic.mac", "must be a unicast address"));
    }
    Ok(octets)
}

fn is_hex(value: &str, digits: usize) -> bool {
    value.len() == digits && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_smbios_date(value: &str) -> bool {
    let parts: Vec<_> = value.split('/').collect();
    let [month, day, year] = parts.as_slice() else {
        return false;
    };
    let parsed = |text: &str, digits: usize| {
        text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit())
    };
    let (Ok(month), Ok(day), Ok(year)) =
        (month.parse::<u8>(), day.parse::<u8>(), year.parse::<u16>())
    else {
        return false;
    };
    parsed(parts[0], 2)
        && parsed(parts[1], 2)
        && parsed(parts[2], 4)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (1990..=2100).contains(&year)
}

pub(crate) fn field(name: &'static str, reason: &'static str) -> HardwareError {
    HardwareError::Field {
        field: name,
        reason,
    }
}
