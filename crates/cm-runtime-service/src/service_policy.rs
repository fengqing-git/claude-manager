/// `QueryServiceConfigW` rejects larger buffers with `RPC_X_BAD_STUB_DATA` (1783).
pub(crate) const SERVICE_CONFIG_BYTES: usize = 8 * 1024;

/// How long the SCM waits before starting the service again after its first failure, its
/// second, and every later one. Guests die with the service's job objects, so nothing holds the
/// first restart back; every start hashes the whole signed release, so a service that can never
/// start doesn't keep the disk busy.
pub(crate) const RESTART_DELAYS_MS: [u32; 3] = [5_000, 30_000, 5 * 60_000];

/// A day without a failure starts the delays over.
pub(crate) const FAILURE_RESET_SECONDS: u32 = 24 * 60 * 60;

/// Accepts only the command line `install` registers for this executable.
pub(crate) fn is_service_command(registered: &str, executable: &str) -> bool {
    let Some(path) = registered
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix("\" --service"))
    else {
        return false;
    };
    !path.contains('"') && path_key(path) == path_key(executable)
}

fn path_key(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_command_must_name_the_installed_executable() {
        let executable = r"D:\Claude Manager\cm-runtime-service.exe";
        for registered in [
            r#""D:\Claude Manager\cm-runtime-service.exe" --service"#,
            r#""d:\claude manager\CM-RUNTIME-SERVICE.EXE" --service"#,
            r#""\\?\D:\Claude Manager\cm-runtime-service.exe" --service"#,
        ] {
            assert!(is_service_command(registered, executable), "{registered}");
        }
        for registered in [
            r"D:\Claude Manager\cm-runtime-service.exe --service",
            r#""D:\Claude Manager\cm-runtime-service.exe""#,
            r#""D:\Claude Manager\cm-runtime-service.exe" --service --debug"#,
            r#""D:\Claude Manager\cm-runtime-service.exe" --install"#,
            r#""C:\Program Files\Claude Manager\cm-runtime-service.exe" --service"#,
            r#""D:\Claude Manager\cm-runtime-service.exe" "x" --service"#,
            r#""D:\Other\cm-runtime-service.exe" --service"#,
            "",
        ] {
            assert!(!is_service_command(registered, executable), "{registered}");
        }
    }

    #[test]
    fn configuration_buffer_stays_within_the_documented_limit() {
        assert_eq!(SERVICE_CONFIG_BYTES, 8192);
        assert_eq!(SERVICE_CONFIG_BYTES % std::mem::size_of::<usize>(), 0);
    }

    #[test]
    fn a_failed_service_comes_back_soon_then_less_often() {
        let [first, second, later] = RESTART_DELAYS_MS;
        assert!((1_000..=10_000).contains(&first), "{first}");
        assert!(first < second && second < later, "{RESTART_DELAYS_MS:?}");
        assert!(later <= 10 * 60_000, "{later}");
        assert_eq!(FAILURE_RESET_SECONDS, 86_400);
        assert!(u64::from(FAILURE_RESET_SECONDS) * 1_000 > u64::from(later));
    }
}
