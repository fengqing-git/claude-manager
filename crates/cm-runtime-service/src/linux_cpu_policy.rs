//! Windows Linux guest CPU arguments shared by the broker and client.

pub const ARGUMENTS: [&str; 4] = [
    "-accel",
    "whpx",
    "-cpu",
    "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt",
];

/// `-accel` value. `ARGUMENTS[1]` stays the plain name so an older peer's checks of it still hold.
pub fn accelerator(kernel_irqchip: bool) -> String {
    if kernel_irqchip {
        format!("{},kernel-irqchip=on", ARGUMENTS[1])
    } else {
        ARGUMENTS[1].to_owned()
    }
}

/// Whether to pass `kernel-irqchip=on` (APIC in the hypervisor), and why or why not. QEMU 11.1
/// turns it on by itself except on a legacy Windows (`ProcessorPerfmonFeatures` unreadable, as
/// on Windows 10 build 19044), where it keeps its own slower APIC unless asked. Asking makes
/// QEMU exit if the hypervisor cannot do it, so it is asked only where both the capability bit
/// and the export QEMU needs are present; every other case keeps QEMU's own choice.
pub fn kernel_irqchip(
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
        return (false, "QEMU enables it by itself on this Windows".into());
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
            "legacy Windows WHPX (no ProcessorPerfmonFeatures) with LocalApicEmulation: QEMU \
             would keep its own APIC"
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
    fn the_accelerator_only_gains_the_irqchip_option() {
        assert_eq!(accelerator(false), "whpx");
        assert_eq!(accelerator(true), "whpx,kernel-irqchip=on");
        assert_eq!(accelerator(false), ARGUMENTS[1]);
    }

    #[test]
    fn a_legacy_windows_with_hypervisor_apic_asks_for_it() {
        let (on, reason) = kernel_irqchip(Ok(Some(features(true, true, false))));
        assert!(on);
        assert!(reason.contains("legacy Windows"));
    }

    #[test]
    fn a_modern_windows_is_left_to_qemu_whatever_else_it_reports() {
        for (apic, state2) in [(true, true), (false, true), (true, false), (false, false)] {
            let (on, reason) = kernel_irqchip(Ok(Some(features(apic, state2, true))));
            assert!(!on);
            assert_eq!(reason, "QEMU enables it by itself on this Windows");
        }
    }

    #[test]
    fn a_legacy_windows_missing_either_part_keeps_qemus_apic_and_says_why() {
        assert_eq!(
            kernel_irqchip(Ok(Some(features(false, true, false)))),
            (false, "the hypervisor reports no LocalApicEmulation".into())
        );
        assert_eq!(
            kernel_irqchip(Ok(Some(features(true, false, false)))),
            (
                false,
                "WinHvPlatform.dll does not export WHvSetVirtualProcessorInterruptControllerState2"
                    .into()
            )
        );
        let (on, reason) = kernel_irqchip(Ok(Some(features(false, false, false))));
        assert!(!on);
        assert!(reason.contains("LocalApicEmulation") && reason.contains(", and "));
    }

    #[test]
    fn an_unknown_platform_never_asks() {
        assert_eq!(
            kernel_irqchip(Ok(None)),
            (false, "WinHvPlatform.dll is missing".into())
        );
        let (on, reason) = kernel_irqchip(Err(std::io::Error::other("access denied")));
        assert!(!on);
        assert_eq!(
            reason,
            "the hypervisor's features are unreadable: access denied"
        );
    }
}
