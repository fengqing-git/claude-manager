use super::catalog::{self, Preset};
use super::generate;
use super::presentation::{
    ArmCpuModel, DiskModel, GpuModel, HardwarePresentation, NicModel, UsbControllerModel,
};
use super::stream::Stream;
use super::{HardwareArch, HardwareError, HardwareProfile};

pub(super) fn generate_new(
    arch: HardwareArch,
    seed: &[u8; 32],
    existing: &[HardwareProfile],
    memory_mib: u32,
) -> Result<HardwareProfile, HardwareError> {
    let candidates: Vec<_> = catalog::for_arch(arch)?
        .iter()
        .filter(|preset| {
            preset
                .memory
                .first()
                .is_none_or(|module| module.kind != "DDR5" || memory_mib >= 8192)
        })
        .collect();
    let same_arch: Vec<_> = existing.iter().filter(|item| item.arch == arch).collect();
    let score = |preset: &&Preset| {
        let preset_uses = same_arch
            .iter()
            .filter(|item| item.preset == preset.id)
            .count();
        let field_uses: usize = same_arch
            .iter()
            .map(|item| {
                usize::from(item.cpu.brand == preset.cpu.brand)
                    + usize::from(item.bios.version == preset.bios.version)
                    + usize::from(item.board.product == preset.board.product)
                    + usize::from(
                        item.disks
                            .first()
                            .is_some_and(|disk| disk.model == preset.disk.model),
                    )
            })
            .sum();
        (preset_uses, field_uses)
    };
    let minimum =
        candidates.iter().map(score).min().ok_or_else(|| {
            HardwareError::Catalog(format!("no presets for {arch} with that memory"))
        })?;
    let preferred: Vec<_> = candidates
        .iter()
        .filter(|item| score(item) == minimum)
        .collect();
    let mut chooser = Stream::new(seed, "new-preset");
    let selected = preferred[chooser.below(preferred.len() as u32) as usize];
    let mut profile = generate::from_preset(selected, seed);
    profile.fit_memory(memory_mib, *seed);
    profile.presentation = Some(presentation(&profile, seed, &same_arch)?);
    profile.validate()?;
    Ok(profile)
}

fn presentation(
    profile: &HardwareProfile,
    seed: &[u8; 32],
    existing: &[&HardwareProfile],
) -> Result<HardwarePresentation, HardwareError> {
    let taken: Vec<_> = existing
        .iter()
        .filter_map(|item| item.presentation.as_ref())
        .collect();
    let arm_cpu = match profile.arch {
        HardwareArch::Aarch64 => Some(least_used(
            ArmCpuModel::for_brand(&profile.cpu.brand).ok_or_else(|| {
                super::profile::field(
                    "presentation.armCpu",
                    "has no supported model for the CPU brand",
                )
            })?,
            taken.iter().filter_map(|item| item.arm_cpu),
            &mut Stream::new(seed, "presentation-cpu"),
        )),
        HardwareArch::X86_64 => None,
    };
    Ok(HardwarePresentation {
        arm_cpu,
        chassis_type: Some(profile.chassis.kind),
        nic: least_used(
            &[NicModel::VirtioModern, NicModel::Vmxnet3],
            taken.iter().map(|item| item.nic),
            &mut Stream::new(seed, "presentation-nic"),
        ),
        disk: least_used(
            &[DiskModel::NvmeIntel, DiskModel::NvmeRedHat],
            taken.iter().map(|item| item.disk),
            &mut Stream::new(seed, "presentation-disk"),
        ),
        gpu: least_used(
            &[GpuModel::Virtio, GpuModel::Bochs],
            taken.iter().map(|item| item.gpu),
            &mut Stream::new(seed, "presentation-gpu"),
        ),
        usb: least_used(
            &[UsbControllerModel::QemuXhci, UsbControllerModel::NecXhci],
            taken.iter().map(|item| item.usb),
            &mut Stream::new(seed, "presentation-usb"),
        ),
    })
}

fn least_used<T: Copy + Eq>(
    candidates: &[T],
    taken: impl Iterator<Item = T>,
    chooser: &mut Stream,
) -> T {
    let mut uses = vec![0usize; candidates.len()];
    for item in taken {
        for (index, candidate) in candidates.iter().enumerate() {
            if item == *candidate {
                uses[index] += 1;
            }
        }
    }
    let minimum = uses
        .iter()
        .copied()
        .min()
        .expect("device candidates are nonempty");
    let preferred: Vec<_> = candidates
        .iter()
        .zip(uses)
        .filter_map(|(candidate, uses)| (uses == minimum).then_some(*candidate))
        .collect();
    preferred[chooser.below(preferred.len() as u32) as usize]
}

#[cfg(test)]
#[path = "edit_compatibility_tests.rs"]
mod edit_compatibility_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::HardwareEdit;

    #[test]
    fn newly_created_machines_prefer_different_identifiers_and_device_models() {
        for seed in 0..32u8 {
            let first = HardwareProfile::generate_new(HardwareArch::Aarch64, [seed; 32], &[], 4096)
                .unwrap();
            let second = HardwareProfile::generate_new(
                HardwareArch::Aarch64,
                [seed ^ 0x53; 32],
                std::slice::from_ref(&first),
                4096,
            )
            .unwrap();
            assert_ne!(first.system.uuid, second.system.uuid);
            assert_ne!(first.board.product, second.board.product);
            assert_ne!(first.bios.version, second.bios.version);
            let a = first.presentation.as_ref().unwrap();
            let b = second.presentation.as_ref().unwrap();
            assert_ne!(a.arm_cpu, b.arm_cpu);
            assert_ne!(a.nic, b.nic);
            assert_ne!(a.disk, b.disk);
            assert_ne!(a.gpu, b.gpu);
            assert_ne!(a.usb, b.usb);
        }
    }

    #[test]
    fn older_profiles_and_generation_keep_their_original_controllers() {
        let profile =
            HardwareProfile::generate_for(HardwareArch::Aarch64, [3; 32], &[], 4096).unwrap();
        assert!(profile.presentation.is_none());
        let value = serde_json::to_value(&profile).unwrap();
        assert!(value.get("presentation").is_none());
        let decoded: HardwareProfile = serde_json::from_value(value).unwrap();
        assert!(decoded.presentation.is_none());
    }

    #[test]
    fn changing_a_preset_or_reseeding_never_replaces_the_disk_or_network_controller() {
        let profile =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [5; 32], &[], 4096).unwrap();
        let other = catalog::for_arch(HardwareArch::Aarch64)
            .unwrap()
            .iter()
            .find(|item| item.id != profile.preset)
            .unwrap();
        for edit in [
            HardwareEdit {
                reseed: Some(true),
                ..HardwareEdit::default()
            },
            HardwareEdit {
                preset: Some(other.id.clone()),
                ..HardwareEdit::default()
            },
        ] {
            let edited = profile.edited(&edit, [9; 32]).unwrap();
            let before = profile.presentation.as_ref().unwrap();
            let after = edited.presentation.as_ref().unwrap();
            assert_eq!(after.nic, before.nic);
            assert_eq!(after.disk, before.disk);
            assert_eq!(after.gpu, before.gpu);
            assert_eq!(after.usb, before.usb);
            assert_eq!(after.chassis_type, Some(edited.chassis.kind));
            assert!(
                ArmCpuModel::for_brand(&edited.cpu.brand)
                    .unwrap()
                    .contains(&after.arm_cpu.unwrap())
            );
            assert_eq!(edited.nic.mac, profile.nic.mac);
        }
    }

    #[test]
    fn changing_the_machine_updates_its_cpu_and_enclosure_without_replacing_controllers() {
        let original =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [14; 32], &[], 4096).unwrap();
        for preset in catalog::for_arch(HardwareArch::Aarch64).unwrap() {
            let edited = original
                .edited(
                    &HardwareEdit {
                        preset: Some(preset.id.clone()),
                        ..HardwareEdit::default()
                    },
                    [42; 32],
                )
                .unwrap();
            let presentation = edited.presentation.as_ref().unwrap();
            assert_eq!(presentation.chassis_type, Some(preset.chassis.kind));
            assert!(
                ArmCpuModel::for_brand(&preset.cpu.brand)
                    .unwrap()
                    .contains(&presentation.arm_cpu.unwrap())
            );
            assert_eq!(
                presentation.nic,
                original.presentation.as_ref().unwrap().nic
            );
            assert_eq!(
                presentation.disk,
                original.presentation.as_ref().unwrap().disk
            );
        }
    }

    #[test]
    fn profiles_without_the_new_enclosure_field_preserve_their_previous_output_contract() {
        let profile =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [15; 32], &[], 4096).unwrap();
        let mut value = serde_json::to_value(&profile).unwrap();
        value["presentation"]
            .as_object_mut()
            .unwrap()
            .remove("chassisType");
        let decoded: HardwareProfile = serde_json::from_value(value.clone()).unwrap();
        decoded.validate().unwrap();
        assert_eq!(decoded.presentation.as_ref().unwrap().chassis_type, None);
        assert_eq!(serde_json::to_value(decoded).unwrap(), value);
    }

    #[test]
    fn new_profiles_refuse_mismatched_enclosures_and_cpu_brand_register_pairs() {
        let profile =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [16; 32], &[], 4096).unwrap();
        let mut changed = profile.clone();
        changed.presentation.as_mut().unwrap().chassis_type =
            Some(if changed.chassis.kind == 10 { 35 } else { 10 });
        assert!(changed.validate().is_err());
        let mut changed = profile;
        changed.cpu.brand = "Unknown CPU".into();
        assert!(changed.validate().is_err());
        changed.presentation.as_mut().unwrap().chassis_type = None;
        changed.validate().unwrap();
    }

    #[test]
    fn presentation_cannot_cross_architectures_or_accept_an_arbitrary_cpu_register() {
        let profile =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [6; 32], &[], 4096).unwrap();
        assert!(
            profile
                .presentation
                .as_ref()
                .unwrap()
                .validate(HardwareArch::X86_64)
                .is_err()
        );
        let mut value = serde_json::to_value(&profile).unwrap();
        value["presentation"]["armCpu"] = serde_json::json!("arbitraryCpu");
        assert!(serde_json::from_value::<HardwareProfile>(value).is_err());
        let x86 = HardwareProfile::generate_new(HardwareArch::X86_64, [6; 32], &[], 4096).unwrap();
        assert!(x86.presentation.as_ref().unwrap().arm_cpu.is_none());
        x86.validate().unwrap();
    }

    #[test]
    fn a_new_nvme_profile_rejects_metadata_the_controller_cannot_present() {
        let profile =
            HardwareProfile::generate_new(HardwareArch::Aarch64, [7; 32], &[], 4096).unwrap();
        let mut oversized = profile.clone();
        oversized.disks[0].model = "A".repeat(41);
        assert!(
            oversized
                .validate()
                .unwrap_err()
                .to_string()
                .contains("disk.model")
        );
        let mut oversized = profile.clone();
        oversized.disks[0].firmware = "123456789".into();
        assert!(
            oversized
                .validate()
                .unwrap_err()
                .to_string()
                .contains("disk.firmware")
        );
        let mut missing = profile;
        missing.disks[0].wwn.clear();
        assert!(
            missing
                .validate()
                .unwrap_err()
                .to_string()
                .contains("disk.wwn")
        );

        let mut older =
            HardwareProfile::generate_for(HardwareArch::Aarch64, [7; 32], &[], 4096).unwrap();
        older.disks[0].model = "A".repeat(41);
        older.disks[0].firmware = "123456789".into();
        older.validate().unwrap();
    }

    #[test]
    fn identities_stay_stable_after_the_available_device_models_are_all_in_use() {
        for arch in [HardwareArch::Aarch64, HardwareArch::X86_64] {
            let mut existing = Vec::new();
            for seed in 0..24u8 {
                let profile =
                    HardwareProfile::generate_new(arch, [seed; 32], &existing, 8192).unwrap();
                let encoded = serde_json::to_string(&profile).unwrap();
                let restored: HardwareProfile = serde_json::from_str(&encoded).unwrap();
                assert_eq!(restored, profile);
                restored.validate().unwrap();
                existing.push(profile);
            }
            let models: Vec<_> = existing
                .iter()
                .map(|item| item.presentation.as_ref().unwrap())
                .collect();
            assert_eq!(
                models
                    .iter()
                    .filter(|item| item.nic == NicModel::VirtioModern)
                    .count(),
                12
            );
            assert_eq!(
                models
                    .iter()
                    .filter(|item| item.disk == DiskModel::NvmeIntel)
                    .count(),
                12
            );
            assert_eq!(
                models
                    .iter()
                    .filter(|item| item.gpu == GpuModel::Virtio)
                    .count(),
                12
            );
            assert_eq!(
                models
                    .iter()
                    .filter(|item| item.usb == UsbControllerModel::QemuXhci)
                    .count(),
                12
            );
        }
    }
}
