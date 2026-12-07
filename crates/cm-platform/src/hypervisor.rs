//! Why Linux VMs can or can't run on this computer, and what turning on Windows Hypervisor
//! Platform did.

use std::io;

/// Whether the hypervisor accounts need is running, and if not, what would fix it. A Mac is
/// only ever `Ready`, `NotRunning`, or `Unknown`.
#[derive(Debug)]
pub enum HypervisorStatus {
    Ready,
    /// The optional Windows feature "Windows Hypervisor Platform" is off.
    FeatureOff,
    /// Windows must restart to finish a change, such as turning the feature on.
    RestartPending,
    /// Nothing waits for a restart, yet there is no hypervisor: hardware virtualization is
    /// off in the BIOS or UEFI settings, or Windows doesn't launch the hypervisor.
    NotRunning,
    Unknown(io::Error),
}

impl HypervisorStatus {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    /// The stable name clients get as the `reason` of `virtualization_unavailable`; `None`
    /// when ready.
    pub fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::FeatureOff => Some("feature_off"),
            Self::RestartPending => Some("restart_pending"),
            Self::NotRunning => Some("not_running"),
            Self::Unknown(_) => Some("unknown"),
        }
    }
}

/// How turning on Windows Hypervisor Platform ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnableOutcome {
    Enabled,
    /// On, once Windows restarts.
    RestartRequired,
    /// The person declined the administrator prompt.
    Cancelled,
    /// DISM failed with this exit code.
    Failed(u32),
}

impl EnableOutcome {
    /// From DISM's exit code: 3010 is `ERROR_SUCCESS_REBOOT_REQUIRED`.
    #[cfg(any(windows, test))]
    pub(crate) fn from_exit_code(code: u32) -> Self {
        match code {
            0 => Self::Enabled,
            3010 => Self::RestartRequired,
            code => Self::Failed(code),
        }
    }
}

/// What Windows Hypervisor Platform offers for guest memory QEMU gave back: what the bundled
/// QEMU's `whpx_release_setup` checks before it refills such memory 2 MiB at a time
/// (`scripts/windows/qemu-patches/0002-windows-refill-given-back-guest-ram.patch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhpxMemoryFeatures {
    /// `WinHvPlatform.dll` exports `WHvAdviseGpaRange`. Windows 10's does not, 22H2 included.
    pub advise_gpa_range: bool,
    /// `WHV_CAPABILITY_FEATURES.PartialUnmap` (`WHvGetCapability(WHvCapabilityCodeFeatures)`).
    pub partial_unmap: bool,
}

impl WhpxMemoryFeatures {
    /// `features` is the whole `WHV_CAPABILITY_FEATURES`; `PartialUnmap` is its lowest bit.
    #[cfg(any(windows, test))]
    pub(crate) fn new(advise_gpa_range: bool, features: u64) -> Self {
        Self {
            advise_gpa_range,
            partial_unmap: features & 1 != 0,
        }
    }
}

/// What decides whether the bundled QEMU runs the guest's APIC in the hypervisor. Its
/// `whpx_accel_init` does so by itself when `ProcessorPerfmonFeatures` is readable
/// (`is_modern_os`; Windows 11 and Server 2022 and later), and on a legacy Windows only if the
/// machine has no PIC (`-machine q35,pic=off`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhpxIrqchipFeatures {
    /// `WHV_CAPABILITY_FEATURES.LocalApicEmulation`.
    pub local_apic_emulation: bool,
    /// `WinHvPlatform.dll` exports `WHvSetVirtualProcessorInterruptControllerState2`, which
    /// QEMU needs together with the capability bit.
    pub interrupt_controller_state2: bool,
    /// `WHvGetCapability(WHvCapabilityCodeProcessorPerfmonFeatures)` succeeds. Where it reports
    /// `WHV_E_UNKNOWN_CAPABILITY` (Windows 10, 0x80370300) QEMU treats the OS as legacy and keeps
    /// its own APIC. Any other failure is not a result: it is an error, never `false`.
    pub perfmon_features: bool,
}

impl WhpxIrqchipFeatures {
    /// `features` is the whole `WHV_CAPABILITY_FEATURES`; `LocalApicEmulation` is its bit 1.
    #[cfg(any(windows, test))]
    pub(crate) fn new(
        interrupt_controller_state2: bool,
        features: u64,
        perfmon_features: bool,
    ) -> Self {
        Self {
            local_apic_emulation: features & 2 != 0,
            interrupt_controller_state2,
            perfmon_features,
        }
    }
}

/// `WHV_E_UNKNOWN_CAPABILITY`: the hypervisor does not know the capability asked for.
#[cfg(any(windows, test))]
const UNKNOWN_CAPABILITY: i32 = 0x8037_0300_u32 as i32;

/// Reads the result of asking for `ProcessorPerfmonFeatures`: readable, or unknown to this
/// Windows. Any other failure, or a missing `WHvGetCapability`, is an error.
#[cfg(any(windows, test))]
pub(crate) fn perfmon_readable(result: io::Result<Option<(u64, u32)>>) -> io::Result<bool> {
    match result {
        Ok(Some(_)) => Ok(true),
        Ok(None) => Err(io::Error::other("WHvGetCapability is missing")),
        Err(error) if error.raw_os_error() == Some(UNKNOWN_CAPABILITY) => Ok(false),
        Err(error) => Err(error),
    }
}

/// `present` is whether `WHvGetCapability` reports a hypervisor, or `None` when its library
/// is missing, which it is until the feature is on. `restart_pending` is asked only when
/// there is no hypervisor.
#[cfg(any(windows, test))]
pub(crate) fn classify(
    present: io::Result<Option<bool>>,
    restart_pending: impl FnOnce() -> io::Result<bool>,
) -> HypervisorStatus {
    let library = match present {
        Ok(Some(true)) => return HypervisorStatus::Ready,
        Ok(present) => present.is_some(),
        Err(error) => return HypervisorStatus::Unknown(error),
    };
    match restart_pending() {
        Ok(true) => HypervisorStatus::RestartPending,
        Ok(false) if library => HypervisorStatus::NotRunning,
        Ok(false) => HypervisorStatus::FeatureOff,
        Err(error) => HypervisorStatus::Unknown(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(
        present: io::Result<Option<bool>>,
        pending: io::Result<bool>,
    ) -> Option<&'static str> {
        classify(present, || pending).reason()
    }

    #[test]
    fn a_running_hypervisor_is_ready_whatever_waits_for_a_restart() {
        assert!(classify(Ok(Some(true)), || Ok(true)).is_ready());
        let status = classify(Ok(Some(true)), || -> io::Result<bool> {
            panic!("a running hypervisor needs no restart check")
        });
        assert!(status.is_ready());
    }

    #[test]
    fn without_a_hypervisor_a_pending_restart_comes_first() {
        assert_eq!(reason(Ok(None), Ok(true)), Some("restart_pending"));
        assert_eq!(reason(Ok(Some(false)), Ok(true)), Some("restart_pending"));
    }

    #[test]
    fn a_missing_library_means_the_feature_is_off() {
        assert_eq!(reason(Ok(None), Ok(false)), Some("feature_off"));
    }

    #[test]
    fn a_library_without_a_hypervisor_means_it_is_not_running() {
        assert_eq!(reason(Ok(Some(false)), Ok(false)), Some("not_running"));
    }

    #[test]
    fn failed_checks_are_unknown() {
        let failed = || io::Error::other("failed");
        assert_eq!(reason(Err(failed()), Ok(true)), Some("unknown"));
        assert_eq!(reason(Ok(None), Err(failed())), Some("unknown"));
        assert_eq!(reason(Ok(Some(false)), Err(failed())), Some("unknown"));
    }

    #[test]
    fn dism_exit_codes() {
        assert_eq!(EnableOutcome::from_exit_code(0), EnableOutcome::Enabled);
        assert_eq!(
            EnableOutcome::from_exit_code(3010),
            EnableOutcome::RestartRequired
        );
        assert_eq!(EnableOutcome::from_exit_code(5), EnableOutcome::Failed(5));
        assert_eq!(
            EnableOutcome::from_exit_code(0x800f_081f),
            EnableOutcome::Failed(0x800f_081f)
        );
    }

    #[test]
    fn partial_unmap_is_the_lowest_feature_bit() {
        assert!(WhpxMemoryFeatures::new(true, 1).partial_unmap);
        assert!(WhpxMemoryFeatures::new(true, 0b111).partial_unmap);
        assert!(!WhpxMemoryFeatures::new(true, 0).partial_unmap);
        assert!(!WhpxMemoryFeatures::new(true, !1).partial_unmap);
        assert!(!WhpxMemoryFeatures::new(false, 1).advise_gpa_range);
    }

    #[test]
    fn only_the_unknown_capability_error_marks_a_legacy_windows() {
        assert!(perfmon_readable(Ok(Some((0, 8)))).unwrap());
        assert!(!perfmon_readable(Err(io::Error::from_raw_os_error(UNKNOWN_CAPABILITY))).unwrap());
        // 0x80070005, access denied as an HRESULT, and a missing function are not "legacy".
        assert!(
            perfmon_readable(Err(io::Error::from_raw_os_error(0x8007_0005_u32 as i32))).is_err()
        );
        assert!(perfmon_readable(Err(io::Error::other("other"))).is_err());
        assert!(perfmon_readable(Ok(None)).is_err());
    }

    #[test]
    fn local_apic_emulation_is_bit_one_of_the_feature_word() {
        assert!(WhpxIrqchipFeatures::new(true, 2, false).local_apic_emulation);
        assert!(WhpxIrqchipFeatures::new(true, 0b111, false).local_apic_emulation);
        assert!(!WhpxIrqchipFeatures::new(true, 1, false).local_apic_emulation);
        assert!(!WhpxIrqchipFeatures::new(true, !2, false).local_apic_emulation);
    }
}
