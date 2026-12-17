//! Developer settings in `CM_*` environment variables.
//!
//! Every Mac-side read of a `CM_*` variable goes through [`env_override`]. Settings that only
//! change how much is logged or shown are always honored. Settings that change what the app
//! trusts (which programs it starts, where its data and secrets live, how accounts run) are
//! honored only by programs outside an app bundle, such as a build folder or an end-to-end
//! run. The programs inside `Claude Manager.app/Contents/MacOS` ignore them, so an
//! environment prepared by someone else (a launch agent, `launchctl setenv`, a shell startup
//! file) cannot point the installed app at another helper, data folder or secret store.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, OnceLock};

/// A `CM_*` variable read on the Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnvOverride {
    /// `CM_LOG`: the log filter.
    Log,
    /// `CM_DEBUG`: error codes in the command line tool's messages.
    Debug,
    /// `CM_WINDOWS_BOOT_DIAGNOSTICS`: bounded Windows QEMU console diagnostics.
    WindowsBootDiagnostics,
    /// `CM_PROFILE`: the development or production profile.
    Profile,
    /// `CM_HOME`: another data folder.
    Home,
    /// `CM_USER_HOME`: another home folder for the user, so tests of separate programs keep
    /// away from the real one.
    UserHome,
    /// `CM_DAEMON_BIN`: the background service that clients start.
    DaemonProgram,
    /// `CM_VMHELPER`: the VM helper.
    VmHelper,
    /// `CM_PROXY_CORE`: the proxy engine for proxies other than SOCKS5.
    ProxyCore,
    /// `CM_SECRETS`: where proxy passwords are kept.
    Secrets,
    /// `CM_RUNTIME`: how accounts run.
    Runtime,
    /// `CM_SELF_TEST`: the desktop shell's self-test.
    SelfTest,
    /// `CM_NATIVE_FIRST_FRAME_DIAGNOSTIC`: test-only native window resize diagnostics.
    NativeFirstFrameDiagnostic,
    /// `CM_NATIVE_UI_FIRST_FRAME_DIAGNOSTICS`: test-only native frame logs.
    NativeUiFirstFrameDiagnostics,
    /// `CM_SERVER_URL`: another Claude Manager account server, such as a local one.
    ServerUrl,
    /// `CM_SERVER_KEYS`: a file of further public keys the account server signs with.
    ServerKeys,
    /// `CM_STORE_KEYS`: a file of further public keys the plugin store signs packages with.
    StoreKeys,
    /// `CM_DESKTOP_DEV_SOCKET`: a Unix socket the app's desktop windows use as the byte
    /// stream of Claude Desktop's display program instead of asking the daemon.
    DesktopDevSocket,
    /// `CM_DESKTOP_SHARED_FRAMES`: `0` sends Windows desktop frames the usual way instead of in
    /// WebView2 shared memory.
    DesktopSharedFrames,
    /// `CM_REMOTE_DAEMON`: the data folder's socket leads to a daemon on another computer, which
    /// clients only connect to (see [`is_remote_daemon`]).
    RemoteDaemon,
    /// `CM_FAKE_CHATS`: the folder whose scripts play the conversations of a daemon with the
    /// simulated runtime. Only in builds with the `fake` feature.
    #[cfg(feature = "fake")]
    FakeChats,
    /// `CM_FAKE_PRESENCE`: `confirm` takes the person's system verification as given in the
    /// development profile, so tests of what needs it run with nobody at the computer. Only in
    /// builds with the `fake` feature.
    #[cfg(feature = "fake")]
    FakePresence,
}

impl EnvOverride {
    pub const ALL: &'static [Self] = &[
        Self::Log,
        Self::Debug,
        Self::WindowsBootDiagnostics,
        Self::Profile,
        Self::Home,
        Self::UserHome,
        Self::DaemonProgram,
        Self::VmHelper,
        Self::ProxyCore,
        Self::Secrets,
        Self::Runtime,
        Self::SelfTest,
        Self::NativeFirstFrameDiagnostic,
        Self::NativeUiFirstFrameDiagnostics,
        Self::ServerUrl,
        Self::ServerKeys,
        Self::StoreKeys,
        Self::DesktopDevSocket,
        Self::DesktopSharedFrames,
        Self::RemoteDaemon,
        #[cfg(feature = "fake")]
        Self::FakeChats,
        #[cfg(feature = "fake")]
        Self::FakePresence,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Log => "CM_LOG",
            Self::Debug => "CM_DEBUG",
            Self::WindowsBootDiagnostics => "CM_WINDOWS_BOOT_DIAGNOSTICS",
            Self::Profile => "CM_PROFILE",
            Self::Home => "CM_HOME",
            Self::UserHome => "CM_USER_HOME",
            Self::DaemonProgram => "CM_DAEMON_BIN",
            Self::VmHelper => "CM_VMHELPER",
            Self::ProxyCore => "CM_PROXY_CORE",
            Self::Secrets => "CM_SECRETS",
            Self::Runtime => "CM_RUNTIME",
            Self::SelfTest => "CM_SELF_TEST",
            Self::NativeFirstFrameDiagnostic => "CM_NATIVE_FIRST_FRAME_DIAGNOSTIC",
            Self::NativeUiFirstFrameDiagnostics => "CM_NATIVE_UI_FIRST_FRAME_DIAGNOSTICS",
            Self::ServerUrl => "CM_SERVER_URL",
            Self::ServerKeys => "CM_SERVER_KEYS",
            Self::StoreKeys => "CM_STORE_KEYS",
            Self::DesktopDevSocket => "CM_DESKTOP_DEV_SOCKET",
            Self::DesktopSharedFrames => "CM_DESKTOP_SHARED_FRAMES",
            Self::RemoteDaemon => "CM_REMOTE_DAEMON",
            #[cfg(feature = "fake")]
            Self::FakeChats => "CM_FAKE_CHATS",
            #[cfg(feature = "fake")]
            Self::FakePresence => "CM_FAKE_PRESENCE",
        }
    }

    /// Whether the setting changes what the app trusts rather than how much it says.
    pub const fn changes_trust(self) -> bool {
        !matches!(
            self,
            Self::Log | Self::Debug | Self::WindowsBootDiagnostics | Self::DesktopSharedFrames
        )
    }
}

/// The variable's value, or `None` when it is unset or this is the installed app and the
/// setting changes trust. Empty values are passed on; each caller decides what they mean.
pub fn env_override(setting: EnvOverride) -> Option<OsString> {
    resolve(setting, is_installed_app(), |name| std::env::var_os(name))
}

/// Whether the data folder's socket leads to a daemon on another computer: `CM_REMOTE_DAEMON`
/// is set to anything but empty, `0`, `off`, `false` or `no`, as for a development build that
/// reaches another computer's Claude Manager through a tunnel. Clients then never start,
/// replace, restart or stop a daemon: none of theirs runs there, and the one they reach runs
/// that computer's accounts. The installed app ignores the variable; a linked window
/// ([`enter_linked_window`]) is always such a client.
pub fn is_remote_daemon() -> bool {
    is_linked_window() || is_switched_on(env_override(EnvOverride::RemoteDaemon).as_deref())
}

static IS_LINKED_WINDOW: AtomicBool = AtomicBool::new(false);

/// Makes this program, for as long as it runs, a window onto a daemon that one of this
/// computer's plugins leads to (`docs/desktop.md`): from then on [`is_remote_daemon`] holds, in
/// the installed app too. Call it before anything reaches for a daemon; there is no way back.
pub fn enter_linked_window() {
    IS_LINKED_WINDOW.store(true, Ordering::SeqCst);
}

/// Whether this program is a linked window: the daemon it talks to may be anyone's program, so
/// nothing it says may do anything on this computer that the person did not ask for.
pub fn is_linked_window() -> bool {
    IS_LINKED_WINDOW.load(Ordering::SeqCst)
}

fn is_switched_on(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| {
        !matches!(
            value.to_string_lossy().trim().to_ascii_lowercase().as_str(),
            "" | "0" | "off" | "false" | "no"
        )
    })
}

/// Whether this program runs from inside an app bundle (`….app/Contents/MacOS/<program>`).
/// When the program file cannot be found, it counts as installed.
pub fn is_installed_app() -> bool {
    static IS_INSTALLED: OnceLock<bool> = OnceLock::new();
    *IS_INSTALLED.get_or_init(|| {
        if cfg!(windows) {
            !cfg!(debug_assertions)
        } else {
            program_path().is_none_or(|path| is_inside_app_bundle(&path))
        }
    })
}

/// Logs one warning, once per process, naming the trust-changing settings that are set but
/// ignored because this is the installed app. Call it once logging is set up.
pub fn warn_about_ignored_overrides() {
    static WARNED: Once = Once::new();
    let ignored = ignored(is_installed_app(), |name| std::env::var_os(name));
    if ignored.is_empty() {
        return;
    }
    WARNED.call_once(|| {
        tracing::warn!(
            variables = %ignored.join(", "),
            "the installed app ignores these developer settings"
        );
    });
}

fn resolve(
    setting: EnvOverride,
    is_installed: bool,
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Option<OsString> {
    if is_installed && setting.changes_trust() {
        return None;
    }
    lookup(setting.name())
}

fn ignored(is_installed: bool, lookup: impl Fn(&str) -> Option<OsString>) -> Vec<&'static str> {
    if !is_installed {
        return Vec::new();
    }
    EnvOverride::ALL
        .iter()
        .copied()
        .filter(|setting| setting.changes_trust() && lookup(setting.name()).is_some())
        .map(EnvOverride::name)
        .collect()
}

/// The program file as the kernel knows it, so a symbolic link (such as `claude1`) counts as
/// the program it points at.
pub(crate) fn program_path() -> Option<std::path::PathBuf> {
    if let Ok(Some(path)) = crate::process::executable_path_of(std::process::id()) {
        return Some(path);
    }
    let path = std::env::current_exe().ok()?;
    std::fs::canonicalize(path).ok()
}

pub(crate) fn is_inside_app_bundle(program: &Path) -> bool {
    let mut folders = program.ancestors().skip(1);
    let (Some(macos), Some(contents), Some(bundle)) =
        (folders.next(), folders.next(), folders.next())
    else {
        return false;
    };
    macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents"))
        && bundle.extension() == Some(OsStr::new("app"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let values: HashMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
            .collect();
        move |name| values.get(name).cloned()
    }

    #[test]
    fn recognizes_programs_inside_an_app_bundle() {
        for inside in [
            "/Applications/Claude Manager.app/Contents/MacOS/cm-daemon",
            "/Users/me/target/release/bundle/macos/Claude Manager.app/Contents/MacOS/cm",
            "/Applications/Utilities/Helper.app/Contents/MacOS/helper",
        ] {
            assert!(is_inside_app_bundle(Path::new(inside)), "{inside}");
        }
        for outside in [
            "/Users/me/claude-manager/target/release/cm-daemon",
            "/Applications/Claude Manager.app/Contents/Resources/cm",
            "/Applications/Claude Manager.app/Contents/MacOS/bin/cm",
            "/Contents/MacOS/cm",
            "/x/Tool.bundle/Contents/MacOS/cm",
            "cm-daemon",
        ] {
            assert!(!is_inside_app_bundle(Path::new(outside)), "{outside}");
        }
    }

    #[test]
    fn only_diagnostic_settings_leave_trust_alone() {
        let harmless: Vec<_> = EnvOverride::ALL
            .iter()
            .copied()
            .filter(|setting| !setting.changes_trust())
            .map(EnvOverride::name)
            .collect();
        assert_eq!(
            harmless,
            [
                "CM_LOG",
                "CM_DEBUG",
                "CM_WINDOWS_BOOT_DIAGNOSTICS",
                // Only turns an optimization off, so one installed build can be measured both ways.
                "CM_DESKTOP_SHARED_FRAMES"
            ]
        );
        for setting in EnvOverride::ALL {
            assert!(setting.name().starts_with("CM_"), "{setting:?}");
        }
    }

    #[test]
    fn installed_programs_honor_the_exact_windows_boot_diagnostics_value() {
        let setting = EnvOverride::WindowsBootDiagnostics;
        assert_eq!(setting.name(), "CM_WINDOWS_BOOT_DIAGNOSTICS");
        for value in ["1", "0", "true", ""] {
            let values = [("CM_WINDOWS_BOOT_DIAGNOSTICS", value)];
            let lookup = environment(&values);
            assert_eq!(resolve(setting, true, &lookup), Some(OsString::from(value)));
            assert!(ignored(true, &lookup).is_empty());
        }
    }

    #[test]
    fn the_installed_app_ignores_settings_that_change_trust() {
        let lookup = environment(&[
            ("CM_HOME", "/tmp/elsewhere"),
            ("CM_VMHELPER", "/tmp/helper"),
            ("CM_LOG", "debug"),
        ]);
        assert_eq!(resolve(EnvOverride::Home, true, &lookup), None);
        assert_eq!(resolve(EnvOverride::VmHelper, true, &lookup), None);
        assert_eq!(
            resolve(EnvOverride::Log, true, &lookup),
            Some(OsString::from("debug"))
        );
        assert_eq!(
            ignored(true, &lookup),
            ["CM_HOME", "CM_VMHELPER"],
            "only set, trust-changing settings are named"
        );
    }

    #[test]
    fn a_remote_daemon_is_any_value_but_an_empty_or_negative_one() {
        for on in ["1", "yes", "true", "on", " 1 ", "TRUE", "remote"] {
            assert!(is_switched_on(Some(OsStr::new(on))), "{on:?}");
        }
        for off in ["", " ", "0", "off", "false", "no", "No", " FALSE "] {
            assert!(!is_switched_on(Some(OsStr::new(off))), "{off:?}");
        }
        assert!(!is_switched_on(None));
    }

    #[test]
    fn the_installed_app_ignores_a_remote_daemon() {
        let setting = EnvOverride::RemoteDaemon;
        assert_eq!(setting.name(), "CM_REMOTE_DAEMON");
        assert!(setting.changes_trust());
        let lookup = environment(&[("CM_REMOTE_DAEMON", "1")]);
        assert_eq!(resolve(setting, true, &lookup), None);
        assert_eq!(resolve(setting, false, &lookup), Some(OsString::from("1")));
        assert_eq!(ignored(true, &lookup), ["CM_REMOTE_DAEMON"]);
    }

    #[test]
    fn installed_programs_ignore_native_window_test_controls() {
        for setting in [
            EnvOverride::NativeFirstFrameDiagnostic,
            EnvOverride::NativeUiFirstFrameDiagnostics,
        ] {
            let values = [(setting.name(), "1")];
            let lookup = environment(&values);
            assert_eq!(resolve(setting, true, &lookup), None);
            assert_eq!(resolve(setting, false, &lookup), Some(OsString::from("1")));
            assert_eq!(ignored(true, &lookup), [setting.name()]);
        }
    }

    #[test]
    fn programs_outside_a_bundle_honor_every_setting() {
        let lookup = environment(&[("CM_HOME", "/tmp/elsewhere"), ("CM_SECRETS", "")]);
        assert_eq!(
            resolve(EnvOverride::Home, false, &lookup),
            Some(OsString::from("/tmp/elsewhere"))
        );
        assert_eq!(
            resolve(EnvOverride::Secrets, false, &lookup),
            Some(OsString::new())
        );
        assert_eq!(resolve(EnvOverride::Runtime, false, &lookup), None);
        assert!(ignored(false, &lookup).is_empty());
    }

    #[test]
    fn test_programs_are_not_the_installed_app() {
        assert!(!is_installed_app());
    }

    /// Run by `a_copy_inside_an_app_bundle_ignores_settings_that_change_trust`.
    #[test]
    #[ignore = "helper process for a_copy_inside_an_app_bundle_ignores_settings_that_change_trust"]
    fn helper_prints_its_settings() {
        if std::env::var_os("PRINT_SETTINGS").is_some() {
            println!(
                "installed={} home={:?} log={:?} profile={:?} remote={}",
                is_installed_app(),
                env_override(EnvOverride::Home),
                env_override(EnvOverride::Log),
                crate::paths::profile_from_env(),
                is_remote_daemon()
            );
        }
    }

    #[test]
    fn a_copy_inside_an_app_bundle_ignores_settings_that_change_trust() {
        let directory = tempfile::tempdir().unwrap();
        let programs = directory.path().join("Test.app/Contents/MacOS");
        std::fs::create_dir_all(&programs).unwrap();
        let program = programs.join("cm-test");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        for profile in [None, Some("dev"), Some("prod"), Some("invalid")] {
            let mut command = std::process::Command::new(&program);
            command
                .args(["--ignored", "--exact", "--nocapture"])
                .arg("overrides::tests::helper_prints_its_settings")
                .env("CM_HOME", "/tmp/elsewhere")
                .env("CM_LOG", "debug")
                .env("CM_REMOTE_DAEMON", "1")
                .env_remove("CM_PROFILE")
                .env("PRINT_SETTINGS", "1");
            if let Some(profile) = profile {
                command.env("CM_PROFILE", profile);
            }
            let output = crate::std_child_output(&mut command).unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                stdout.contains(
                    "installed=true home=None log=Some(\"debug\") profile=Ok(Prod) remote=false"
                ),
                "{stdout}"
            );
        }
    }

    #[test]
    fn programs_outside_a_bundle_keep_profile_overrides_and_build_defaults() {
        let default = if cfg!(debug_assertions) {
            "Ok(Dev)"
        } else {
            "Ok(Prod)"
        };
        for (profile, expected) in [
            (None, default),
            (Some("dev"), "Ok(Dev)"),
            (Some("prod"), "Ok(Prod)"),
            (Some("invalid"), "Err(InvalidProfile"),
        ] {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--ignored", "--exact", "--nocapture"])
                .arg("overrides::tests::helper_prints_its_settings")
                .env("CM_HOME", "/tmp/elsewhere")
                .env("CM_LOG", "debug")
                .env("CM_REMOTE_DAEMON", "1")
                .env_remove("CM_PROFILE")
                .env("PRINT_SETTINGS", "1");
            if let Some(profile) = profile {
                command.env("CM_PROFILE", profile);
            }
            let output = crate::std_child_output(&mut command).unwrap();
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("installed=false"), "{stdout}");
            assert!(stdout.contains(&format!("profile={expected}")), "{stdout}");
            assert!(stdout.contains("remote=true"), "{stdout}");
        }
    }
}
