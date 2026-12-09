//! When Linux on Windows hands the memory it frees back (`HypervisorCaps::memory_return`). The
//! bundled QEMU refills given-back memory 2 MiB at a time (Windows QEMU patch 0002), but only
//! where Windows offers what that needs; elsewhere the hypervisor faults it back one 4 KiB page
//! at a time, about 15-20 s per GiB, so Linux gives memory back only while the account is quiet.

use crate::MemoryReturn;
use cm_platform::WhpxMemoryFeatures;
use std::io;

/// Patch 0002's own test (`whpx_release_setup`): it unmaps given-back memory, and so refills
/// it quickly, only with `WHV_CAPABILITY_FEATURES.PartialUnmap` and an exported
/// `WHvAdviseGpaRange`. Otherwise `WhileIdle`, and why.
pub(crate) fn choose(
    features: io::Result<Option<WhpxMemoryFeatures>>,
) -> (MemoryReturn, Option<String>) {
    let reason = match features {
        Ok(Some(features)) => {
            let missing = [
                (!features.advise_gpa_range)
                    .then_some("WinHvPlatform.dll does not export WHvAdviseGpaRange"),
                (!features.partial_unmap).then_some("the hypervisor reports no PartialUnmap"),
            ];
            let missing: Vec<_> = missing.into_iter().flatten().collect();
            if missing.is_empty() {
                return (MemoryReturn::Always, None);
            }
            missing.join(", and ")
        }
        Ok(None) => "WinHvPlatform.dll is missing".to_owned(),
        Err(error) => format!("the hypervisor's features are unreadable: {error}"),
    };
    (MemoryReturn::WhileIdle, Some(reason))
}

/// Decided once per process: neither the library nor the hypervisor changes without a restart.
#[cfg(windows)]
pub(super) fn this_pc() -> MemoryReturn {
    static CHOSEN: std::sync::OnceLock<MemoryReturn> = std::sync::OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let (chosen, reason) = choose(cm_platform::whpx_memory_features());
        if let Some(reason) = reason {
            tracing::warn!(
                %reason,
                "Linux gives freed memory back only while the account is quiet (MemoryReturn::WhileIdle): QEMU cannot refill it quickly here (patch 0002)"
            );
        }
        chosen
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(advise_gpa_range: bool, partial_unmap: bool) -> WhpxMemoryFeatures {
        WhpxMemoryFeatures {
            advise_gpa_range,
            partial_unmap,
        }
    }

    #[test]
    fn always_with_both_features() {
        assert_eq!(
            choose(Ok(Some(features(true, true)))),
            (MemoryReturn::Always, None)
        );
    }

    #[test]
    fn windows_10_returns_memory_only_while_quiet() {
        let (chosen, reason) = choose(Ok(Some(features(false, true))));
        assert_eq!(chosen, MemoryReturn::WhileIdle);
        assert_eq!(
            reason.as_deref(),
            Some("WinHvPlatform.dll does not export WHvAdviseGpaRange")
        );
    }

    #[test]
    fn without_partial_unmap_nothing_is_unmapped() {
        let (chosen, reason) = choose(Ok(Some(features(true, false))));
        assert_eq!(chosen, MemoryReturn::WhileIdle);
        assert_eq!(
            reason.as_deref(),
            Some("the hypervisor reports no PartialUnmap")
        );
    }

    #[test]
    fn every_missing_feature_is_named() {
        let (chosen, reason) = choose(Ok(Some(features(false, false))));
        assert_eq!(chosen, MemoryReturn::WhileIdle);
        assert_eq!(
            reason.as_deref(),
            Some(
                "WinHvPlatform.dll does not export WHvAdviseGpaRange, and the hypervisor reports no PartialUnmap"
            )
        );
    }

    #[test]
    fn an_unknown_platform_returns_memory_only_while_quiet() {
        let (chosen, reason) = choose(Ok(None));
        assert_eq!(chosen, MemoryReturn::WhileIdle);
        assert_eq!(reason.as_deref(), Some("WinHvPlatform.dll is missing"));

        let (chosen, reason) = choose(Err(io::Error::other("access denied")));
        assert_eq!(chosen, MemoryReturn::WhileIdle);
        assert_eq!(
            reason.as_deref(),
            Some("the hypervisor's features are unreadable: access denied")
        );
    }
}
