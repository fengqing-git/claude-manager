//! A switch for Windows test PCs that aren't in any domain: in a build with the `helper-test`
//! feature, starting the service with `--test-force-helper` sends local requesters through the
//! helper account path. Release builds never have the feature, and `scripts/windows/package.py`
//! refuses a service binary that carries `MARKER` unless it is asked for a test package.

#[cfg(feature = "helper-test")]
use std::sync::atomic::{AtomicBool, Ordering};

/// `sc.exe start ClaudeManagerRuntime --test-force-helper`.
#[cfg(any(feature = "helper-test", test))]
pub(crate) const ARGUMENT: &str = "--test-force-helper";

/// In every `helper-test` build of the service, so packaging can refuse it.
#[cfg(feature = "helper-test")]
pub(crate) const MARKER: &str = "cm-runtime-service helper-test build";

#[cfg(feature = "helper-test")]
static FORCED: AtomicBool = AtomicBool::new(false);

/// Whether the service's start arguments (its name first) ask for the switch.
#[cfg(any(feature = "helper-test", test))]
pub(crate) fn forces(arguments: &[String]) -> bool {
    arguments
        .iter()
        .skip(1)
        .any(|argument| argument == ARGUMENT)
}

#[cfg(feature = "helper-test")]
pub(crate) fn force() {
    FORCED.store(true, Ordering::Release);
}

/// Always `false` without the feature.
pub(crate) fn is_forced() -> bool {
    #[cfg(feature = "helper-test")]
    {
        FORCED.load(Ordering::Acquire)
    }
    #[cfg(not(feature = "helper-test"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_start_argument_after_the_service_name_forces_the_helper() {
        let arguments = |list: &[&str]| {
            list.iter()
                .map(|value| (*value).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(forces(&arguments(&["ClaudeManagerRuntime", ARGUMENT])));
        assert!(!forces(&arguments(&[ARGUMENT])));
        assert!(!forces(&arguments(&["ClaudeManagerRuntime"])));
        assert!(!forces(&arguments(&[
            "ClaudeManagerRuntime",
            "--test-force-helper=1"
        ])));
        assert!(!forces(&[]));
    }

    #[cfg(not(feature = "helper-test"))]
    #[test]
    fn builds_without_the_feature_never_force_the_helper() {
        assert!(!is_forced());
    }

    #[cfg(feature = "helper-test")]
    #[test]
    fn test_builds_force_the_helper_once_asked_and_carry_the_marker() {
        force();
        assert!(is_forced());
        assert_eq!(MARKER, "cm-runtime-service helper-test build");
    }
}
