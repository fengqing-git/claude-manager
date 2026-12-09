//! Windows Linux guest CPU arguments shared by the broker and client.

pub const ARGUMENTS: [&str; 4] = [
    "-accel",
    "whpx",
    "-cpu",
    "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt,+aes,+pclmulqdq",
];

/// `-machine` value. Without the PIC, QEMU 11.1's WHPX accelerator runs the APIC in the
/// hypervisor on its own (see `pic_off`); the plain `q35` is what every other case passes.
pub fn machine(pic_off: bool) -> &'static str {
    if pic_off { "q35,pic=off" } else { "q35" }
}

/// Whether to drop the PIC (`-machine q35,pic=off`), and why or why not. QEMU 11.1 enables the
/// hypervisor's APIC unless the Windows is legacy (`ProcessorPerfmonFeatures` unknown, as on
/// Windows 10 build 19044) and the machine has a PIC; without the PIC it enables it when the
/// hypervisor has `LocalApicEmulation` and the library exports
/// `WHvSetVirtualProcessorInterruptControllerState2`, and otherwise stays quietly on its own
/// APIC. So the PIC is dropped only where all three hold, i.e. where QEMU then changes its
/// APIC; every other case, Windows 11 and unreadable features included, keeps `q35` as is.
pub fn pic_off(
    features: std::io::Result<Option<cm_platform::WhpxIrqchipFeatures>>,
) -> (bool, String) {
    let features = match features {
        Ok(Some(features)) => features,
        Ok(None) => return (false, "WinHvPlatform.dll is missing".into()),
        Err(error) => {
            return (
                false,
                format!("the hypervisor's features are unreadable: {error}"),
            );
        }
    };
    if features.perfmon_features {
        return (
            false,
            "QEMU enables the hypervisor APIC by itself on this Windows".into(),
        );
    }
    let missing = [
        (!features.local_apic_emulation).then_some("the hypervisor reports no LocalApicEmulation"),
        (!features.interrupt_controller_state2).then_some(
            "WinHvPlatform.dll does not export WHvSetVirtualProcessorInterruptControllerState2",
        ),
    ];
    let missing: Vec<_> = missing.into_iter().flatten().collect();
    if missing.is_empty() {
        (
            true,
            "legacy Windows WHPX (no ProcessorPerfmonFeatures) with LocalApicEmulation: without \
             the PIC QEMU runs the APIC in the hypervisor"
                .into(),
        )
    } else {
        (false, missing.join(", and "))
    }
}

/// QEMU splits x86 `-cpu` options on every comma and has no escape for them, so commas
/// are dropped rather than doubled.
pub fn model(brand: Option<&str>) -> String {
    match brand {
        Some(brand) => format!("{},model-id={}", ARGUMENTS[3], brand.replace(',', "")),
        None => ARGUMENTS[3].to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brand_changes_only_the_cpuid_text_and_cannot_append_features() {
        assert_eq!(model(None), ARGUMENTS[3]);
        assert_eq!(
            model(Some("Example,-sse4.2,vendor=AuthenticAMD")),
            format!(
                "{},model-id=Example-sse4.2vendor=AuthenticAMD",
                ARGUMENTS[3]
            )
        );
    }

    fn features(
        local_apic_emulation: bool,
        state2: bool,
        perfmon: bool,
    ) -> cm_platform::WhpxIrqchipFeatures {
        cm_platform::WhpxIrqchipFeatures {
            local_apic_emulation,
            interrupt_controller_state2: state2,
            perfmon_features: perfmon,
        }
    }

    #[test]
    fn the_machine_only_gains_pic_off() {
        assert_eq!(machine(false), "q35");
        assert_eq!(machine(true), "q35,pic=off");
    }

    #[test]
    fn a_legacy_windows_with_hypervisor_apic_drops_the_pic() {
        let (on, reason) = pic_off(Ok(Some(features(true, true, false))));
        assert!(on);
        assert!(reason.contains("legacy Windows"));
    }

    #[test]
    fn a_modern_windows_is_left_to_qemu_whatever_else_it_reports() {
        for (apic, state2) in [(true, true), (false, true), (true, false), (false, false)] {
            let (on, reason) = pic_off(Ok(Some(features(apic, state2, true))));
            assert!(!on);
            assert_eq!(
                reason,
                "QEMU enables the hypervisor APIC by itself on this Windows"
            );
        }
    }

    #[test]
    fn a_legacy_windows_missing_either_part_keeps_the_pic_and_says_why() {
        assert_eq!(
            pic_off(Ok(Some(features(false, true, false)))),
            (false, "the hypervisor reports no LocalApicEmulation".into())
        );
        assert_eq!(
            pic_off(Ok(Some(features(true, false, false)))),
            (
                false,
                "WinHvPlatform.dll does not export WHvSetVirtualProcessorInterruptControllerState2"
                    .into()
            )
        );
        let (on, reason) = pic_off(Ok(Some(features(false, false, false))));
        assert!(!on);
        assert!(reason.contains("LocalApicEmulation") && reason.contains(", and "));
    }

    #[test]
    fn an_unknown_platform_keeps_the_pic() {
        assert_eq!(
            pic_off(Ok(None)),
            (false, "WinHvPlatform.dll is missing".into())
        );
        let (on, reason) = pic_off(Err(std::io::Error::other("access denied")));
        assert!(!on);
        assert_eq!(
            reason,
            "the hypervisor's features are unreadable: access denied"
        );
    }
}
