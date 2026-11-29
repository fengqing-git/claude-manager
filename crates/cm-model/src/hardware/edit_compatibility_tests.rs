use super::*;
use crate::HardwareEdit;

fn legacy_profile(arch: HardwareArch) -> HardwareProfile {
    let profile = HardwareProfile::generate_new(arch, [43; 32], &[], 4096).unwrap();
    let mut saved = serde_json::to_value(profile).unwrap();
    saved["presentation"]
        .as_object_mut()
        .unwrap()
        .remove("chassisType");
    let restored: HardwareProfile = serde_json::from_value(saved).unwrap();
    assert_eq!(restored.presentation.as_ref().unwrap().chassis_type, None);
    restored
}

fn different_arm_brand(profile: &HardwareProfile) -> String {
    let previous = profile.presentation.as_ref().unwrap().arm_cpu.unwrap();
    catalog::for_arch(HardwareArch::Aarch64)
        .unwrap()
        .iter()
        .find(|preset| {
            !ArmCpuModel::for_brand(&preset.cpu.brand)
                .unwrap()
                .contains(&previous)
        })
        .unwrap()
        .cpu
        .brand
        .clone()
}

#[test]
fn legacy_known_cpu_brand_edits_preserve_the_saved_midr_and_controllers() {
    let original = legacy_profile(HardwareArch::Aarch64);
    let brand = different_arm_brand(&original);
    let edited = original
        .edited(
            &HardwareEdit {
                cpu_brand: Some(brand.clone()),
                ..HardwareEdit::default()
            },
            [44; 32],
        )
        .unwrap();
    assert_eq!(edited.cpu.brand, brand);
    assert_eq!(edited.presentation, original.presentation);
    assert_eq!(edited.nic.mac, original.nic.mac);
    edited.validate().unwrap();
}

#[test]
fn legacy_cpu_brand_edits_continue_accepting_other_valid_brand_strings() {
    for arch in [HardwareArch::Aarch64, HardwareArch::X86_64] {
        let original = legacy_profile(arch);
        let brand = "Custom Desktop CPU @ 2.0GHz";
        let edited = original
            .edited(
                &HardwareEdit {
                    cpu_brand: Some(brand.into()),
                    ..HardwareEdit::default()
                },
                [45; 32],
            )
            .unwrap();
        assert_eq!(edited.cpu.brand, brand);
        assert_eq!(edited.presentation, original.presentation);
        edited.validate().unwrap();
    }
}

#[test]
fn legacy_machine_edits_and_reseeding_preserve_the_saved_presentation() {
    for arch in [HardwareArch::Aarch64, HardwareArch::X86_64] {
        let original = legacy_profile(arch);
        let mut edits = vec![HardwareEdit {
            reseed: Some(true),
            ..HardwareEdit::default()
        }];
        edits.extend(
            catalog::for_arch(arch)
                .unwrap()
                .iter()
                .map(|preset| HardwareEdit {
                    preset: Some(preset.id.clone()),
                    ..HardwareEdit::default()
                }),
        );
        for edit in edits {
            let edited = original.edited(&edit, [46; 32]).unwrap();
            assert_eq!(edited.presentation, original.presentation);
            assert_eq!(edited.nic.mac, original.nic.mac);
            edited.validate().unwrap();
        }
    }
}

#[test]
fn new_cpu_brand_edits_keep_requiring_a_matching_supported_midr() {
    let original =
        HardwareProfile::generate_new(HardwareArch::Aarch64, [47; 32], &[], 4096).unwrap();
    let brand = different_arm_brand(&original);
    let edited = original
        .edited(
            &HardwareEdit {
                cpu_brand: Some(brand.clone()),
                ..HardwareEdit::default()
            },
            [48; 32],
        )
        .unwrap();
    let presentation = edited.presentation.as_ref().unwrap();
    assert!(
        ArmCpuModel::for_brand(&brand)
            .unwrap()
            .contains(&presentation.arm_cpu.unwrap())
    );
    assert_eq!(presentation.chassis_type, Some(edited.chassis.kind));
    assert_eq!(
        presentation.nic,
        original.presentation.as_ref().unwrap().nic
    );
    assert_eq!(
        presentation.disk,
        original.presentation.as_ref().unwrap().disk
    );
    assert!(
        original
            .edited(
                &HardwareEdit {
                    cpu_brand: Some("Custom Desktop CPU @ 2.0GHz".into()),
                    ..HardwareEdit::default()
                },
                [49; 32],
            )
            .is_err()
    );
}
