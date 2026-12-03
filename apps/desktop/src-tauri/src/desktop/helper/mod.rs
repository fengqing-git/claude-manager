//! macOS: each desktop app of each account runs in a helper app of its own inside Claude
//! Manager.app (`Contents/Helpers`): `Claude.app` for Claude Desktop, `Chrome.app` for its
//! Google Chrome. One process per account and app, so each has its own Dock icon (the
//! app's, with the account's badge), ⌘Tab entry, menu bar and Dock menu. The helper is this same
//! program started with [`HOST_FLAG`], and its bundle says which app it runs: it talks to the
//! daemon itself, hosts the session's windows with the same session code, and keeps running when
//! Claude Manager quits; it ends with the session (the person quits it, the app exits, or the
//! account or daemon stops). Claude Manager launches it, hears its status and brings it forward
//! over the helper's socket in the data folder's `run/` ([`socket_path`]).

mod appkit;
mod client;
mod host;
mod launch;
mod protocol;
mod server;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cm_model::{DesktopApp, InstanceId, Language};

use super::status::AppKey;

pub(crate) use self::client::DesktopHelpers;
pub(crate) use self::host::run;
pub(crate) use self::server::HelperHost;

/// `--desktop-host <account id>`: run as that account's helper of the bundle's app.
pub(crate) const HOST_FLAG: &str = "--desktop-host";
/// `--language <tag>`: the menus' language, as Claude Manager's interface uses.
const LANGUAGE_FLAG: &str = "--language";
/// Where a development build looks for the helper, next to its program
/// (`scripts/macos/desktop-helper.sh dev`); `.noindex` keeps it out of Spotlight.
const DEVELOPMENT_FOLDER: &str = "desktop-helper.noindex";
/// macOS limits a socket path to 104 bytes with its final NUL.
const MAX_SOCKET_PATH: usize = 103;

/// What sets one app's helper apart.
struct Kind {
    app: DesktopApp,
    /// The helper's bundle identifier is Claude Manager's with this added.
    bundle_suffix: &'static str,
    /// The helper bundle's name in `Contents/Helpers`; its Dock name is that without `.app`.
    bundle_name: &'static str,
    /// What its socket and lock in `run/` start with.
    file_prefix: &'static str,
}

const CLAUDE: Kind = Kind {
    app: DesktopApp::Claude,
    bundle_suffix: ".desktop",
    bundle_name: "Claude.app",
    file_prefix: "desktop-",
};

const CHROME: Kind = Kind {
    app: DesktopApp::Chrome,
    bundle_suffix: ".chrome",
    bundle_name: "Chrome.app",
    file_prefix: "chrome-",
};

fn kind(app: DesktopApp) -> &'static Kind {
    match app {
        DesktopApp::Claude => &CLAUDE,
        DesktopApp::Chrome => &CHROME,
    }
}

/// The app whose helper a bundle with this identifier is; none for Claude Manager's own.
fn app_of_bundle(identifier: &str) -> Option<DesktopApp> {
    [CLAUDE, CHROME]
        .into_iter()
        .find(|kind| identifier.ends_with(kind.bundle_suffix))
        .map(|kind| kind.app)
}

/// How this run of the program starts.
pub(crate) enum Start {
    /// The helper of one account's app.
    Host(HostLaunch),
    /// The helper opened without an account (a Dock icon kept in the Dock): it opens Claude
    /// Manager instead and quits.
    OpenMain,
    /// Claude Manager itself.
    Main,
}

pub(crate) struct HostLaunch {
    pub(super) key: AppKey,
    pub(crate) language: Option<Language>,
}

/// Only a helper bundle runs as a helper: Claude Manager's own program ignores the flag, so
/// a mistyped launch can never put a second "Claude Manager" in the Dock.
pub(crate) fn start() -> Start {
    let Some(app) = appkit::bundle_identifier().and_then(|id| app_of_bundle(&id)) else {
        return Start::Main;
    };
    match host_launch(app, std::env::args_os().skip(1)) {
        Some(launch) => Start::Host(launch),
        None => Start::OpenMain,
    }
}

/// The helper opened by itself (kept in the Dock, or from Finder): Claude Manager, which
/// holds it in `Contents/Helpers`, opens instead.
pub(crate) fn open_main() -> std::process::ExitCode {
    let main = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .ok()
        .and_then(|program| {
            // …/Claude Manager.app/Contents/Helpers/Claude.app/Contents/MacOS/claude-manager
            let main = program.ancestors().nth(6)?.to_path_buf();
            (main.extension()? == "app").then_some(main)
        });
    if let Some(main) = main {
        // A plain `open` of a bundle path: Launch Services brings Claude Manager up.
        #[allow(clippy::disallowed_methods)]
        let opened = std::process::Command::new("/usr/bin/open")
            .arg(&main)
            .status();
        if let Err(error) = opened {
            eprintln!("Claude: could not open Claude Manager: {error}");
        }
    }
    std::process::ExitCode::SUCCESS
}

fn host_launch(app: DesktopApp, args: impl IntoIterator<Item = OsString>) -> Option<HostLaunch> {
    let mut instance = None;
    let mut language = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == HOST_FLAG {
            instance = Some(args.next()?.to_str()?.parse().ok()?);
        } else if arg == LANGUAGE_FLAG {
            language = args.next().and_then(|tag| tag.to_str()?.parse().ok());
        }
    }
    Some(HostLaunch {
        key: AppKey::new(instance?, app),
        language,
    })
}

fn launch_args(instance: InstanceId, language: Language) -> Vec<String> {
    vec![
        HOST_FLAG.to_owned(),
        instance.to_string(),
        LANGUAGE_FLAG.to_owned(),
        language.as_str().to_owned(),
    ]
}

/// In Claude Desktop's helper, while it is the active app: lets Google Chrome's helper make
/// itself active (macOS refuses an app that asks without being let). Nothing in Claude
/// Manager's own program, which activates helpers itself. On the main thread.
pub(crate) fn yield_to_chrome() {
    let Some(main) = appkit::bundle_identifier()
        .and_then(|own| own.strip_suffix(CLAUDE.bundle_suffix).map(str::to_owned))
    else {
        return;
    };
    appkit::yield_activation(&format!("{main}{}", CHROME.bundle_suffix));
}

/// Shows `png` as this helper's Dock icon. On the main thread.
pub(crate) fn show_dock_icon(png: &[u8]) {
    if !appkit::set_dock_icon(png) {
        tracing::debug!("could not show the Dock icon");
    }
}

/// `run/desktop-<the account id's first 8 hex digits>.sock` (`chrome-` for Google Chrome's),
/// short enough for long home folder names; the helper's hello says the whole id. `None` when
/// even that does not fit.
fn socket_path(run_dir: &Path, key: AppKey) -> Option<PathBuf> {
    let prefix = kind(key.app).file_prefix;
    let path = run_dir.join(format!("{prefix}{}.sock", short_id(key.instance)));
    (path.as_os_str().len() <= MAX_SOCKET_PATH).then_some(path)
}

/// The lock a helper holds for its whole run: one helper per account and app.
fn lock_path(run_dir: &Path, key: AppKey) -> PathBuf {
    let prefix = kind(key.app).file_prefix;
    run_dir.join(format!("{prefix}{}.lock", key.instance.as_uuid().simple()))
}

fn short_id(instance: InstanceId) -> String {
    instance.as_uuid().simple().to_string()[..8].to_owned()
}

/// Whether a file in `run/` is some helper's socket.
fn is_socket_name(name: &str) -> bool {
    [CLAUDE, CHROME].iter().any(|kind| {
        name.strip_prefix(kind.file_prefix)
            .and_then(|rest| rest.strip_suffix(".sock"))
            .is_some_and(|id| id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_account_and_language_of_a_helper_launch() {
        let instance = InstanceId::generate();
        let args = launch_args(instance, Language::ZhTw);
        let app = DesktopApp::Chrome;
        let launch = host_launch(app, args.into_iter().map(OsString::from)).unwrap();
        assert_eq!(launch.key, AppKey::new(instance, app));
        assert_eq!(launch.language, Some(Language::ZhTw));
        assert!(
            host_launch(app, ["-psn_0_1".into()]).is_none(),
            "no account"
        );
        assert!(host_launch(app, [HOST_FLAG.into(), "not-an-id".into()]).is_none());
        let unknown = [
            HOST_FLAG.into(),
            instance.to_string().into(),
            LANGUAGE_FLAG.into(),
            "xx".into(),
        ];
        assert_eq!(host_launch(app, unknown).unwrap().language, None);
    }

    #[test]
    fn a_helpers_bundle_says_which_app_it_runs() {
        for (identifier, app) in [
            ("dev.zoe.claude-manager.desktop", Some(DesktopApp::Claude)),
            ("dev.zoe.claude-manager.chrome", Some(DesktopApp::Chrome)),
            (
                "dev.zoe.claude-manager.dev.desktop",
                Some(DesktopApp::Claude),
            ),
            (
                "dev.zoe.claude-manager.dev.chrome",
                Some(DesktopApp::Chrome),
            ),
            ("dev.zoe.claude-manager", None),
            ("dev.zoe.claude-manager.dev", None),
        ] {
            assert_eq!(app_of_bundle(identifier), app, "{identifier}");
        }
        // As `scripts/macos/desktop-helper.sh` names them.
        let script = include_str!("../../../../../../scripts/macos/desktop-helper.sh");
        for kind in [CLAUDE, CHROME] {
            assert!(script.contains(kind.bundle_name), "{}", kind.bundle_name);
            assert!(
                script.contains(kind.bundle_suffix),
                "{}",
                kind.bundle_suffix
            );
        }
    }

    #[test]
    fn names_a_short_socket_per_account_and_refuses_one_too_long() {
        let instance = InstanceId::generate();
        let run = Path::new("/Users/a/run");
        let claude = AppKey::claude(instance);
        let chrome = AppKey::new(instance, DesktopApp::Chrome);
        for key in [claude, chrome] {
            let path = socket_path(run, key).unwrap();
            let name = path.file_name().unwrap().to_str().unwrap();
            assert!(is_socket_name(name), "{name}");
        }
        assert_ne!(socket_path(run, claude), socket_path(run, chrome));
        assert_ne!(lock_path(run, claude), lock_path(run, chrome));
        assert!(!is_socket_name("cm.sock"));
        assert!(!is_socket_name("desktop-1234567.sock"));
        assert!(!is_socket_name("desktop-1234567z.sock"));
        let long = PathBuf::from(format!("/{}", "x".repeat(90)));
        assert!(socket_path(&long, claude).is_none());
    }
}
