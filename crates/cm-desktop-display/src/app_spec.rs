//! Which app a session runs, and everything that differs between them: Claude Desktop (the
//! default), or Google Chrome, the account's browser.

use std::path::Path;
use std::time::Duration;

use crate::presence::RESTART_GRACE;

/// Google Chrome restarts itself (`chrome://restart`) by starting the new browser before the
/// old one is gone, so a quit need not be waited on for long.
const CHROME_RESTART_GRACE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AppKind {
    #[default]
    Claude,
    Chrome,
}

#[derive(Debug)]
pub(crate) struct AppSpec {
    /// What is run, and with which arguments.
    pub command: &'static str,
    pub args: &'static [&'static str],
    /// The running executable, when it is not what `command` resolves to: Google Chrome's
    /// command is a shell script that ends as this program.
    pub program: Option<&'static str>,
    pub package: &'static str,
    /// The icon's name in the hicolor theme, and where else it may be found.
    pub icon_name: &'static str,
    pub other_icons: &'static [&'static str],
    /// Files under `~/.cache/cm-desktop`.
    pub log_name: &'static str,
    pub window_size_name: &'static str,
    /// Secrets (Claude Desktop's sign-in, the key to Chrome's cookies and saved passwords) are
    /// kept in the account's keyring, whose password this computer holds.
    pub has_keyring: bool,
    /// A restart can leave the old main process behind (see `instances`).
    pub has_lingering: bool,
    /// Asked first to quit as its own Exit menu item quits it (`stopping`): only then does
    /// Google Chrome write what it keeps in memory, cookies among them for up to 30 s. The
    /// SIGTERM that follows otherwise counts for it as the session ending, which skips that.
    pub asks_to_quit_first: bool,
    /// Stopped by its main process first, which then ends its helpers itself; a signal to all
    /// of them at once would look like a crash to the next start.
    pub stops_main_first: bool,
    /// How long no window connection may last before the app counts as gone.
    pub restart_grace: Duration,
}

const CLAUDE: AppSpec = AppSpec {
    command: "claude-desktop",
    args: &[
        "--ozone-platform=wayland",
        "--enable-wayland-ime",
        "--wayland-text-input-version=3",
        "--disable-gpu",
        "--password-store=gnome-libsecret",
    ],
    program: None,
    package: "claude-desktop",
    icon_name: "claude-desktop",
    other_icons: &["usr/share/pixmaps/claude-desktop.png"],
    log_name: "claude-desktop.log",
    window_size_name: "main-window-size",
    has_keyring: true,
    has_lingering: true,
    asks_to_quit_first: false,
    stops_main_first: false,
    restart_grace: RESTART_GRACE,
};

/// The default profile (`~/.config/google-chrome`): one instance per account, which every
/// later launch hands its pages to. Cookies and passwords an earlier `--password-store=basic`
/// kept stay readable; Chrome encrypts with the keyring's key what it writes from then on.
///
/// `--enable-unsafe-swiftshader` gives pages WebGL, drawn by the processor. The GPU process then
/// runs without its seccomp filter; the renderers keep their sandbox (`docs/security.md`).
const CHROME: AppSpec = AppSpec {
    command: "/usr/bin/google-chrome-stable",
    args: &[
        "--ozone-platform=wayland",
        "--enable-wayland-ime",
        "--wayland-text-input-version=3",
        "--disable-gpu",
        "--enable-unsafe-swiftshader",
        "--password-store=gnome-libsecret",
        "--no-first-run",
        "--no-default-browser-check",
    ],
    program: Some("/opt/google/chrome/chrome"),
    package: "google-chrome-stable",
    icon_name: "google-chrome",
    other_icons: &[
        "usr/share/pixmaps/google-chrome.png",
        "opt/google/chrome/product_logo_256.png",
        "opt/google/chrome/product_logo_128.png",
    ],
    log_name: "google-chrome.log",
    window_size_name: "main-window-size-chrome",
    has_keyring: true,
    has_lingering: false,
    asks_to_quit_first: true,
    stops_main_first: true,
    restart_grace: CHROME_RESTART_GRACE,
};

impl AppKind {
    /// `--app`'s value.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "claude" => Some(Self::Claude),
            "chrome" => Some(Self::Chrome),
            _ => None,
        }
    }

    pub fn spec(self) -> &'static AppSpec {
        match self {
            Self::Claude => &CLAUDE,
            Self::Chrome => &CHROME,
        }
    }

    /// Whether a `/proc/<pid>/cmdline` is one of Chromium's helpers, not a main process.
    /// Google Chrome rewrites its helpers' command lines into one string with spaces.
    pub fn is_helper_command_line(self, command_line: &[u8]) -> bool {
        command_line
            .split(|byte| *byte == 0 || (self == Self::Chrome && *byte == b' '))
            .any(|argument| argument.starts_with(b"--type="))
    }
}

/// Whether `exe`, a process's `/proc/<pid>/exe`, is `program`. An update replaces the file
/// under an app that is open, and Linux then says so after the name.
pub(crate) fn is_executable_of(exe: &Path, program: &Path) -> bool {
    let exe = exe.as_os_str().as_encoded_bytes();
    let name = exe.strip_suffix(b" (deleted)").unwrap_or(exe);
    name == program.as_os_str().as_encoded_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_desktop_is_the_default_and_runs_as_before() {
        let spec = AppKind::default().spec();
        assert_eq!(spec.command, "claude-desktop");
        assert_eq!(
            spec.args,
            [
                "--ozone-platform=wayland",
                "--enable-wayland-ime",
                "--wayland-text-input-version=3",
                "--disable-gpu",
                "--password-store=gnome-libsecret",
            ]
        );
        assert_eq!(spec.program, None);
        assert_eq!(spec.log_name, "claude-desktop.log");
        assert_eq!(spec.window_size_name, "main-window-size");
        assert_eq!(spec.restart_grace, RESTART_GRACE);
        assert!(spec.has_keyring && spec.has_lingering);
        assert!(!spec.asks_to_quit_first && !spec.stops_main_first);
    }

    #[test]
    fn google_chrome_keeps_its_secrets_in_the_keyring_and_has_files_of_its_own() {
        let (claude, chrome) = (AppKind::Claude.spec(), AppKind::Chrome.spec());
        assert_eq!(chrome.command, "/usr/bin/google-chrome-stable");
        assert_eq!(
            chrome.args,
            [
                "--ozone-platform=wayland",
                "--enable-wayland-ime",
                "--wayland-text-input-version=3",
                "--disable-gpu",
                "--enable-unsafe-swiftshader",
                "--password-store=gnome-libsecret",
                "--no-first-run",
                "--no-default-browser-check",
            ]
        );
        assert_eq!(chrome.program, Some("/opt/google/chrome/chrome"));
        assert_eq!(chrome.package, "google-chrome-stable");
        assert_eq!(chrome.icon_name, "google-chrome");
        assert!(chrome.has_keyring && !chrome.has_lingering);
        assert!(chrome.asks_to_quit_first && chrome.stops_main_first);
        assert_ne!(chrome.log_name, claude.log_name);
        assert_ne!(chrome.window_size_name, claude.window_size_name);
    }

    #[test]
    fn names_the_apps() {
        assert_eq!(AppKind::from_name("claude"), Some(AppKind::Claude));
        assert_eq!(AppKind::from_name("chrome"), Some(AppKind::Chrome));
        assert_eq!(AppKind::from_name("Chrome"), None);
        assert_eq!(AppKind::from_name(""), None);
    }

    #[test]
    fn tells_helpers_from_main_processes() {
        let main = b"/opt/google/chrome/chrome\0--disable-gpu\0https://example.com/\0";
        let helper = b"/opt/google/chrome/chrome\0--type=zygote\0";
        let rewritten = b"/opt/google/chrome/chrome --type=renderer --lang=en-US\0";
        for kind in [AppKind::Claude, AppKind::Chrome] {
            assert!(!kind.is_helper_command_line(main));
            assert!(kind.is_helper_command_line(helper));
        }
        assert!(AppKind::Chrome.is_helper_command_line(rewritten));
        assert!(!AppKind::Claude.is_helper_command_line(rewritten));
    }

    #[test]
    fn knows_the_app_also_after_an_update_replaced_its_files() {
        let chrome = Path::new("/opt/google/chrome/chrome");
        for exe in [
            "/opt/google/chrome/chrome",
            "/opt/google/chrome/chrome (deleted)",
        ] {
            assert!(is_executable_of(Path::new(exe), chrome), "{exe}");
        }
        for other in [
            "/opt/google/chrome/chrome_crashpad_handler",
            "/opt/google/chrome/chrome_crashpad_handler (deleted)",
            "/usr/bin/chrome",
            " (deleted)",
        ] {
            assert!(!is_executable_of(Path::new(other), chrome), "{other}");
        }
    }
}
