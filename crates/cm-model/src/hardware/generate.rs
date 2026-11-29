//! Building a profile from a catalog entry, and the small deterministic generator behind it.
//!
//! The same seed always produces the same serials, so a profile can be regenerated for a test
//! and compared; the daemon hands in random bytes for real accounts.

use uuid::Uuid;

use super::catalog::{self, Preset, SerialFormat};
use super::identity::{
    AcpiIdentity, BiosIdentity, BoardIdentity, ChassisIdentity, CpuIdentity, DiskIdentity,
    DisplayIdentity, GpuIdentity, HardwareArch, MemoryModule, NicIdentity, PROFILE_VERSION,
    SystemIdentity, TpmIdentity, UsbDevice,
};
use super::profile::{HardwareEdit, HardwareError, HardwareProfile, field};
use super::stream::Stream;

pub(super) fn generate(
    arch: HardwareArch,
    seed: &[u8; 32],
    taken: &[String],
    memory_mib: Option<u32>,
) -> Result<HardwareProfile, HardwareError> {
    let all = catalog::for_arch(arch)?;
    if all.is_empty() {
        return Err(HardwareError::Catalog(format!("no presets for {arch}")));
    }
    // A DDR5 machine cannot have the small memory a 4 GiB guest was given: DDR5 modules start
    // at 8 GiB, so such a profile would have to invent a part number or describe no module.
    let presets: Vec<&Preset> = all
        .iter()
        .filter(|preset| {
            memory_mib.is_none_or(|memory_mib| {
                preset
                    .memory
                    .first()
                    .is_none_or(|module| module.kind != "DDR5" || memory_mib >= 8192)
            })
        })
        .collect();
    if presets.is_empty() {
        return Err(HardwareError::Catalog(format!(
            "no presets for {arch} with that memory"
        )));
    }
    let mut chooser = Stream::new(seed, "preset");
    let unused: Vec<&Preset> = presets
        .iter()
        .copied()
        .filter(|preset| !taken.iter().any(|id| id == &preset.id))
        .collect();
    let chosen: &Preset = if unused.is_empty() {
        presets[chooser.below(presets.len() as u32) as usize]
    } else {
        unused[chooser.below(unused.len() as u32) as usize]
    };
    Ok(from_preset(chosen, seed))
}

pub(super) fn edit(
    profile: &HardwareProfile,
    edit: &HardwareEdit,
    seed: &[u8; 32],
) -> Result<HardwareProfile, HardwareError> {
    let mut next = match (&edit.preset, edit.reseed.unwrap_or(false)) {
        (Some(id), _) if id != &profile.preset => {
            from_preset(catalog::require(id, profile.arch)?, seed)
        }
        (_, true) => from_preset(catalog::require(&profile.preset, profile.arch)?, seed),
        _ => profile.clone(),
    };
    // The address is part of the seed's network configuration and never changes.
    next.nic.mac.clone_from(&profile.nic.mac);
    next.presentation.clone_from(&profile.presentation);
    if let Some(value) = &edit.cpu_brand {
        // x86 `-cpu` splits its options on every comma without an escape, so a comma would
        // end `model-id` and start another CPU property.
        if value.contains(',') {
            return Err(field("cpu.brand", "must not contain commas"));
        }
        next.cpu.brand.clone_from(value);
    }
    if let Some(presentation) = &mut next.presentation
        && presentation.chassis_type.is_some()
    {
        presentation.align_cpu(&next.cpu.brand, seed)?;
        presentation.chassis_type = Some(next.chassis.kind);
    }
    if let Some(value) = &edit.board_serial {
        next.board.serial.clone_from(value);
    }
    if let Some(value) = &edit.board_asset_tag {
        next.board.asset_tag.clone_from(value);
    }
    if let Some(value) = &edit.bios_version {
        next.bios.version.clone_from(value);
    }
    if let Some(value) = &edit.bios_release_date {
        next.bios.release_date.clone_from(value);
    }
    if let Some(value) = &edit.system_serial {
        next.system.serial.clone_from(value);
    }
    if let Some(value) = &edit.system_sku {
        next.system.sku.clone_from(value);
    }
    if let Some(value) = &edit.system_uuid {
        next.system.uuid = parse_uuid("system.uuid", value)?;
    }
    if let Some(value) = &edit.chassis_serial {
        next.chassis.serial.clone_from(value);
    }
    if let Some(value) = &edit.disk_serial {
        let disk = next
            .disks
            .first_mut()
            .ok_or_else(|| field("disk", "is missing"))?;
        disk.serial.clone_from(value);
    }
    if let Some(value) = &edit.disk_wwn {
        let disk = next
            .disks
            .first_mut()
            .ok_or_else(|| field("disk", "is missing"))?;
        disk.wwn.clone_from(value);
    }
    if let Some(value) = &edit.gpu_serial {
        next.gpu.serial.clone_from(value);
    }
    if let Some(value) = &edit.gpu_uuid {
        next.gpu.uuid = parse_uuid("gpu.uuid", value)?;
    }
    next.validate()?;
    Ok(next)
}

fn parse_uuid(name: &'static str, value: &str) -> Result<Uuid, HardwareError> {
    Uuid::parse_str(value.trim()).map_err(|_| field(name, "must be a UUID"))
}

pub(super) fn from_preset(preset: &Preset, seed: &[u8; 32]) -> HardwareProfile {
    let mut board = Stream::new(seed, "board");
    let mut system = Stream::new(seed, "system");
    let mut chassis = Stream::new(seed, "chassis");
    let mut disk = Stream::new(seed, "disk");
    let mut nic = Stream::new(seed, "nic");
    let mut gpu = Stream::new(seed, "gpu");
    let mut usb = Stream::new(seed, "usb");
    let mut display = Stream::new(seed, "display");

    let disks = vec![DiskIdentity {
        model: preset.disk.model.clone(),
        serial: serial(&mut disk, preset.disk.serial_format),
        wwn: wwn(&mut disk, &preset.disk.wwn_prefix),
        firmware: preset.disk.firmware.clone(),
        size_gib: preset.disk.size_gib,
        bus: preset.disk.bus.clone(),
    }];

    HardwareProfile {
        version: PROFILE_VERSION,
        arch: preset.arch,
        presentation: None,
        preset: preset.id.clone(),
        preset_label: preset.label.clone(),
        cpu: CpuIdentity {
            vendor: preset.cpu.vendor,
            brand: preset.cpu.brand.clone(),
            family: preset.cpu.family,
            family_code: preset.cpu.family_code,
            model: preset.cpu.model,
            stepping: preset.cpu.stepping,
            cores: preset.cpu.cores,
            threads: preset.cpu.threads,
            socket: preset.cpu.socket.clone(),
        },
        board: BoardIdentity {
            manufacturer: preset.board.manufacturer.clone(),
            product: preset.board.product.clone(),
            version: preset.board.version.clone(),
            serial: serial(&mut board, preset.board.serial_format),
            asset_tag: serial(&mut board, preset.board.asset_format),
        },
        bios: BiosIdentity {
            vendor: preset.bios.vendor.clone(),
            version: preset.bios.version.clone(),
            release_date: preset.bios.release_date.clone(),
            smbios_version: preset.bios.smbios_version.clone(),
            uefi: true,
        },
        system: SystemIdentity {
            manufacturer: preset.system.manufacturer.clone(),
            product: preset.system.product.clone(),
            version: preset.system.version.clone(),
            serial: serial(&mut system, preset.system.serial_format),
            uuid: uuid(&mut system),
            sku: preset.system.sku.clone(),
            family: preset.system.family.clone(),
        },
        chassis: ChassisIdentity {
            manufacturer: preset.chassis.manufacturer.clone(),
            version: preset.chassis.version.clone(),
            serial: serial(&mut chassis, preset.chassis.asset_format),
            asset_tag: serial(&mut chassis, preset.chassis.asset_format),
            kind: preset.chassis.kind,
        },
        memory: preset
            .memory
            .iter()
            .map(|module| MemoryModule {
                bank: module.bank.clone(),
                manufacturer: module.manufacturer.clone(),
                part_number: module.part_number.clone(),
                serial: serial(&mut board, module.serial_format),
                speed_mts: module.speed_mts,
                size_mib: module.size_mib,
                kind: module.kind.clone(),
            })
            .collect(),
        memory_summary: preset.memory_summary.clone(),
        disks,
        nic: NicIdentity {
            vendor: preset.nic.vendor.clone(),
            model: preset.nic.model.clone(),
            mac: mac(&mut nic, &preset.nic.oui),
            pci_vendor: preset.nic.pci_vendor,
            pci_device: preset.nic.pci_device,
        },
        gpu: GpuIdentity {
            vendor: preset.gpu.vendor.clone(),
            model: preset.gpu.model.clone(),
            serial: serial(&mut gpu, preset.gpu.serial_format),
            uuid: uuid(&mut gpu),
            vbios: preset.gpu.vbios.clone(),
            pci_vendor: preset.gpu.pci_vendor,
            pci_device: preset.gpu.pci_device,
        },
        usb: preset
            .usb
            .iter()
            .map(|device| UsbDevice {
                vendor_id: device.vendor_id,
                product_id: device.product_id,
                description: device.description.clone(),
                serial: serial(&mut usb, device.serial_format),
            })
            .collect(),
        tpm: preset.tpm.as_ref().map(|tpm| TpmIdentity {
            manufacturer: tpm.manufacturer.clone(),
            firmware_version: tpm.firmware_version.clone(),
            vendor_id: tpm.vendor_id.clone(),
        }),
        display: DisplayIdentity {
            manufacturer: preset.display.manufacturer.clone(),
            product_id: preset.display.product_id,
            serial: display.below(9_999_999),
            model: preset.display.model.clone(),
            year: preset.display.year,
        },
        acpi: AcpiIdentity {
            oem_id: preset.acpi.oem_id.clone(),
            oem_table_id: preset.acpi.oem_table_id.clone(),
            creator: preset.acpi.creator.clone(),
        },
    }
}

/// The vendor's own serial format; every value is upper-case alphanumeric in the shape that
/// vendor prints on the label.
fn serial(stream: &mut Stream, format: SerialFormat) -> String {
    match format {
        SerialFormat::AsusBoard => prefixed(stream, "M", 14),
        SerialFormat::DellTag => stream.alnum(7),
        SerialFormat::LenovoBoard => prefixed(stream, "PF", 6),
        SerialFormat::AppleSerial => prefixed(stream, "C02", 9),
        SerialFormat::AppleBoard => prefixed(stream, "C02", 14),
        SerialFormat::SamsungSsd => prefixed(stream, "S6Z1NX0T", 7),
        SerialFormat::WdSsd => prefixed(stream, "WC", 10),
        SerialFormat::KioxiaSsd => prefixed(stream, "71Q0", 9),
        SerialFormat::SkHynixSsd => prefixed(stream, "AF", 10),
        SerialFormat::AppleSsd => prefixed(stream, "0BA", 14),
        SerialFormat::SeagateHdd => prefixed(stream, "ZR", 6),
        SerialFormat::Alnum10 => stream.alnum(10),
        SerialFormat::Alnum12 => stream.alnum(12),
        SerialFormat::Alnum15 => stream.alnum(15),
        SerialFormat::Hex8 => stream.hex(8),
        SerialFormat::Hex12 => stream.hex(12),
        SerialFormat::Hex16 => stream.hex(16),
    }
}

fn prefixed(stream: &mut Stream, prefix: &str, digits: usize) -> String {
    let mut value = String::with_capacity(prefix.len() + digits);
    value.push_str(prefix);
    value.push_str(&stream.alnum(digits));
    value
}

/// A World Wide Name: the vendor's registered prefix, then the drive's own digits.
fn wwn(stream: &mut Stream, prefix: &str) -> String {
    let digits = 16usize.saturating_sub(prefix.len());
    let mut value = String::with_capacity(16);
    value.push_str(prefix);
    value.push_str(&stream.hex(digits));
    value
}

fn mac(stream: &mut Stream, oui: &str) -> String {
    let first = stream.byte();
    let second = stream.byte();
    let third = stream.byte();
    format!("{oui}:{first:02x}:{second:02x}:{third:02x}")
}

fn uuid(stream: &mut Stream) -> Uuid {
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        let value = stream.next().to_be_bytes();
        chunk.copy_from_slice(&value[..chunk.len()]);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_builds_the_same_profile() {
        let seed = [7u8; 32];
        let first = generate(HardwareArch::X86_64, &seed, &[], None).expect("catalog");
        let second = generate(HardwareArch::X86_64, &seed, &[], None).expect("catalog");
        assert_eq!(first, second);
        assert_eq!(first.nic.mac, second.nic.mac);
    }

    #[test]
    fn different_seeds_differ_in_their_serials_and_identifiers() {
        let first = generate(HardwareArch::X86_64, &[1u8; 32], &[], None).expect("catalog");
        let second = generate(HardwareArch::X86_64, &[2u8; 32], &[], None).expect("catalog");
        let mut differences = 0;
        for (left, right) in [
            (&first.system.serial, &second.system.serial),
            (
                &first.system.uuid.to_string(),
                &second.system.uuid.to_string(),
            ),
            (&first.board.serial, &second.board.serial),
            (&first.nic.mac, &second.nic.mac),
            (&first.disks[0].serial, &second.disks[0].serial),
        ] {
            differences += usize::from(left != right);
        }
        assert_eq!(differences, 5);
    }

    #[test]
    fn accounts_avoid_presets_that_are_already_taken() {
        let presets: Vec<String> = catalog::for_arch(HardwareArch::X86_64)
            .expect("catalog")
            .iter()
            .map(|preset| preset.id.clone())
            .collect();
        let taken = presets[..presets.len() - 1].to_vec();
        for seed in 0..8u8 {
            let profile =
                generate(HardwareArch::X86_64, &[seed; 32], &taken, None).expect("catalog");
            assert_eq!(profile.preset, presets[presets.len() - 1]);
        }
    }

    #[test]
    fn reseeding_keeps_the_preset_and_changes_the_serials() {
        let profile = generate(HardwareArch::Aarch64, &[3u8; 32], &[], None).expect("catalog");
        let edit = HardwareEdit {
            reseed: Some(true),
            ..HardwareEdit::default()
        };
        let next = profile.edited(&edit, [4u8; 32]).expect("edit");
        assert_eq!(next.preset, profile.preset);
        assert_eq!(next.cpu, profile.cpu);
        assert_eq!(next.nic.mac, profile.nic.mac);
        assert_ne!(next.system.uuid, profile.system.uuid);
    }

    #[test]
    fn switching_preset_regenerates_and_refuses_the_other_architecture() {
        let profile = generate(HardwareArch::X86_64, &[5u8; 32], &[], None).expect("catalog");
        let other = catalog::for_arch(HardwareArch::X86_64)
            .expect("catalog")
            .iter()
            .find(|preset| preset.id != profile.preset)
            .expect("two presets");
        let edit = HardwareEdit {
            preset: Some(other.id.clone()),
            ..HardwareEdit::default()
        };
        let next = profile.edited(&edit, [6u8; 32]).expect("edit");
        assert_eq!(next.preset, other.id);

        let wrong = HardwareEdit {
            preset: Some(
                catalog::for_arch(HardwareArch::Aarch64).expect("catalog")[0]
                    .id
                    .clone(),
            ),
            ..HardwareEdit::default()
        };
        assert!(matches!(
            profile.edited(&wrong, [6u8; 32]),
            Err(HardwareError::WrongArch { .. })
        ));
    }
}
