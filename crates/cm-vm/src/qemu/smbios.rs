//! `-smbios` arguments built from an account's hardware profile.
//!
//! These values populate DMI tables and the fields exposed through `/sys/class/dmi/id`.
//! QEMU accepts one entry per type, so only the first memory module is described.

use cm_model::{CpuVendor, HardwareProfile};

use super::config::escape;
use crate::error::VmError;

/// `type=0`'s `uefi` and `vm` flags need QEMU 9.1 or newer. The signed runtime pins a release
/// at least that recent; the flags matter because QEMU otherwise marks the firmware as a
/// virtual machine, which `dmidecode` prints.
const TYPE0_BOOT_FLAGS: bool = true;

/// The bare `type=N,...` values, which is what the launch protocols carry to the process that
/// actually runs QEMU on each platform.
pub fn values(profile: &HardwareProfile) -> Result<Vec<String>, VmError> {
    profile
        .validate()
        .map_err(|error| VmError::InvalidSpec(format!("invalid hardware profile: {error}")))?;
    let mut result = Vec::with_capacity(7);
    let mut add = |value: String| result.push(value);

    let mut bios = fields("0")
        .text("vendor", &profile.bios.vendor)
        .text("version", &profile.bios.version)
        .text("date", &profile.bios.release_date);
    if TYPE0_BOOT_FLAGS {
        // UEFI firmware, and no "this is a virtual machine" bit: QEMU sets it by default.
        bios = bios.flag("uefi", profile.bios.uefi).flag("vm", false);
    }
    add(bios.finish());

    add(fields("1")
        .text("manufacturer", &profile.system.manufacturer)
        .text("product", &profile.system.product)
        .text("version", &profile.system.version)
        .text("serial", &profile.system.serial)
        .text("sku", &profile.system.sku)
        .text("family", &profile.system.family)
        .text("uuid", &profile.system.uuid.to_string())
        .finish());

    add(fields("2")
        .text("manufacturer", &profile.board.manufacturer)
        .text("product", &profile.board.product)
        .text("version", &profile.board.version)
        .text("serial", &profile.board.serial)
        .text("asset", &profile.board.asset_tag)
        .finish());

    add(fields("3")
        .text("manufacturer", &profile.chassis.manufacturer)
        .text("version", &profile.chassis.version)
        .text("serial", &profile.chassis.serial)
        .text("asset", &profile.chassis.asset_tag)
        .finish());

    add(fields("4")
        .text("sock_pfx", &profile.cpu.socket)
        .number("processor-family", profile.cpu.family_code)
        .text("manufacturer", cpu_vendor(&profile.cpu.vendor))
        .text("version", &profile.cpu.brand)
        .text("part", &profile.cpu.brand)
        .finish());

    if let Some(module) = profile.memory.first() {
        add(fields("17")
            .text("loc_pfx", "DIMM")
            .text("bank", &module.bank)
            .text("manufacturer", &module.manufacturer)
            .text("serial", &module.serial)
            .text("part", &module.part_number)
            .number("speed", module.speed_mts)
            .finish());
    }

    add(fields("41")
        .text("designation", "Onboard LAN")
        .text("kind", "ethernet")
        .number("instance", 1)
        .text("pcidev", "managed-net")
        .finish());

    Ok(result)
}

/// The vendor string SMBIOS type 4 carries, which is not the CPUID vendor.
fn cpu_vendor(vendor: &CpuVendor) -> &'static str {
    match vendor {
        CpuVendor::Intel => "Intel(R) Corporation",
        CpuVendor::Amd => "Advanced Micro Devices, Inc.",
        CpuVendor::Apple => "Apple Inc.",
    }
}

struct Fields(Vec<String>);

fn fields(kind: &str) -> Fields {
    Fields(vec![format!("type={kind}")])
}

impl Fields {
    fn text(mut self, key: &str, value: &str) -> Self {
        self.0.push(format!("{key}={}", escape(value)));
        self
    }

    fn number(mut self, key: &str, value: impl std::fmt::Display) -> Self {
        self.0.push(format!("{key}={value}"));
        self
    }

    fn flag(mut self, key: &str, value: bool) -> Self {
        self.0
            .push(format!("{key}={}", if value { "on" } else { "off" }));
        self
    }

    fn finish(self) -> String {
        self.0.join(",")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // Fixtures must fail immediately.
mod tests {
    use cm_model::{HardwareArch, HardwareEdit, MemoryModule};

    use super::*;

    fn profile(arch: HardwareArch) -> HardwareProfile {
        HardwareProfile::generate(arch, [0x5a; 32], &[]).unwrap()
    }

    fn values(profile: &HardwareProfile) -> Vec<String> {
        super::values(profile).unwrap()
    }

    #[test]
    fn describes_every_part_qemu_can_describe() {
        let profile = profile(HardwareArch::X86_64);
        let values = values(&profile);
        assert_eq!(values.len(), 7);
        for kind in ["type=0", "type=1", "type=2", "type=3", "type=4"] {
            assert!(values.iter().any(|value| value.starts_with(kind)), "{kind}");
        }
        assert!(values.iter().any(|value| value.starts_with("type=17")));
        assert!(values.iter().any(|value| value.starts_with("type=41")));
        assert!(
            values
                .iter()
                .any(|value| value.contains(&profile.system.uuid.to_string()))
        );
    }

    #[test]
    fn the_launch_protocols_receive_bare_values_without_repeats() {
        let values = values(&profile(HardwareArch::Aarch64));
        assert_eq!(values.len(), 6);
        let mut kinds: Vec<&str> = values
            .iter()
            .map(|value| value.split(',').next().unwrap())
            .collect();
        let count = kinds.len();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), count);
        assert!(values.iter().all(|value| value.starts_with("type=")));
    }

    #[test]
    fn clears_the_virtual_machine_bit_and_claims_uefi() {
        let values = values(&profile(HardwareArch::X86_64));
        let bios = values
            .iter()
            .find(|value| value.starts_with("type=0,"))
            .unwrap();
        assert!(bios.contains("uefi=on"), "{bios}");
        assert!(bios.contains("vm=off"), "{bios}");
        assert!(!bios.contains(",release="), "{bios}");
    }

    #[test]
    fn a_machine_with_soldered_memory_describes_no_module() {
        let profile = profile(HardwareArch::Aarch64);
        assert!(profile.memory.is_empty());
        let values = values(&profile);
        assert!(!values.iter().any(|value| value.starts_with("type=17")));
    }

    #[test]
    fn commas_are_doubled_so_qemu_reads_the_value_back_intact() {
        let mut profile = profile(HardwareArch::X86_64);
        profile.board.manufacturer = "Micro-Star International Co., Ltd.".into();
        let values = values(&profile);
        let board = values
            .iter()
            .find(|value| value.starts_with("type=2,"))
            .unwrap();
        assert!(board.contains("Co.,, Ltd."), "{board}");
    }

    #[test]
    fn a_hand_edited_profile_is_checked_before_it_reaches_the_command_line() {
        let profile = profile(HardwareArch::X86_64);
        let broken = profile
            .edited(
                &HardwareEdit {
                    system_serial: Some("contains\nnewline".into()),
                    ..HardwareEdit::default()
                },
                [0; 32],
            )
            .unwrap_err();
        assert!(broken.to_string().contains("system.serial"));
    }

    #[test]
    fn the_module_speed_reaches_smbios() {
        let mut profile = profile(HardwareArch::X86_64);
        profile.memory[0] = MemoryModule {
            speed_mts: 5600,
            ..profile.memory[0].clone()
        };
        let values = values(&profile);
        let module = values
            .iter()
            .find(|value| value.starts_with("type=17,"))
            .unwrap();
        assert!(module.contains("speed=5600"), "{module}");
        assert!(module.contains("bank=P0 CHANNEL A"), "{module}");
        assert!(module.contains("loc_pfx=DIMM"), "{module}");
    }
}
