//! macOS: each account's desktop app runs in a helper app of its own, `Claude.app` inside
//! Claude Manager.app (`Contents/Helpers`), one process per account, so it has its own Dock
//! icon (Claude Desktop's, with the account's badge), ⌘Tab entry, menu bar and Dock menu. The
//! helper is this same program started with [`HOST_FLAG`]: it talks to the daemon itself,
//! hosts the account's windows with the same session code, and keeps running when Claude
//! Manager quits; it ends with the session (the person quits it, Claude Desktop exits, or the
//! account or daemon stops). Claude Manager launches it, hears its status and brings it
//! forward over the helper's socket in the data folder's `run/` ([`socket_path`]).

mod appkit;
mod client;
mod host;
mod launch;
mod protocol;
mod server;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cm_model::{InstanceId, Language};

pub(crate) use self::client::DesktopHelpers;
pub(crate) use self::host::run;
pub(crate) use self::server::HelperHost;

/// `--desktop-host <account id>`: run as the helper of that account's desktop app.
pub(crate) const HOST_FLAG: &str = "--desktop-host";
/// `--language <tag>`: the menus' language, as Claude Manager's interface uses.
const LANGUAGE_FLAG: &str = "--language";
/// The helper's bundle identifier is Claude Manager's with this added.
const BUNDLE_SUFFIX: &str = ".desktop";
/// The helper bundle's name in `Contents/Helpers`; its Dock name is "Claude".
const BUNDLE_NAME: &str = "Claude.app";
/// Where a development build looks for the helper, next to its program
/// (`scripts/macos/desktop-helper.sh dev`); `.noindex` keeps it out of Spotlight.
const DEVELOPMENT_FOLDER: &str = "desktop-helper.noindex";
/// macOS limits a socket path to 104 bytes with its final NUL.
const MAX_SOCKET_PATH: usize = 103;

/// How this run of the program starts.
pub(crate) enum Start {
    /// The helper of one account.
    Host(HostLaunch),
    /// The helper opened without an account (a Dock icon kept in the Dock): it opens Claude
    /// Manager instead and quits.
    OpenMain,
    /// Claude Manager itself.
    Main,
}

pub(crate) struct HostLaunch {
    pub(crate) instance: InstanceId,
    pub(crate) language: Option<Language>,
}

/// Only the helper bundle runs as a helper: Claude Manager's own program ignores the flag, so
/// a mistyped launch can never put a second "Claude Manager" in the Dock.
pub(crate) fn start() -> Start {
    if !appkit::bundle_identifier().is_some_and(|id| id.ends_with(BUNDLE_SUFFIX)) {
        return Start::Main;
    }
    match host_launch(std::env::args_os().skip(1)) {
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

fn host_launch(args: impl IntoIterator<Item = OsString>) -> Option<HostLaunch> {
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
        instance: instance?,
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

/// Shows `png` as this helper's Dock icon. On the main thread.
pub(crate) fn show_dock_icon(png: &[u8]) {
    if !appkit::set_dock_icon(png) {
        tracing::debug!("could not show the Dock icon");
    }
}

/// `run/desktop-<the account id's first 8 hex digits>.sock`, short enough for long home folder
/// names; the helper's hello says the whole id. `None` when even that does not fit.
pub(crate) fn socket_path(run_dir: &Path, instance: InstanceId) -> Option<PathBuf> {
    let path = run_dir.join(format!("desktop-{}.sock", short_id(instance)));
    (path.as_os_str().len() <= MAX_SOCKET_PATH).then_some(path)
}

/// The lock a helper holds for its whole run: one helper per account.
fn lock_path(run_dir: &Path, instance: InstanceId) -> PathBuf {
    run_dir.join(format!("desktop-{}.lock", instance.as_uuid().simple()))
}

fn short_id(instance: InstanceId) -> String {
    instance.as_uuid().simple().to_string()[..8].to_owned()
}

/// Whether a file in `run/` is some helper's socket.
fn is_socket_name(name: &str) -> bool {
    name.strip_prefix("desktop-")
        .and_then(|rest| rest.strip_suffix(".sock"))
        .is_some_and(|id| id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_account_and_language_of_a_helper_launch() {
        let instance = InstanceId::generate();
        let args = launch_args(instance, Language::ZhTw);
        let launch = host_launch(args.into_iter().map(OsString::from)).unwrap();
        assert_eq!(launch.instance, instance);
        assert_eq!(launch.language, Some(Language::ZhTw));
        assert!(host_launch(["-psn_0_1".into()]).is_none(), "no account");
        assert!(host_launch([HOST_FLAG.into(), "not-an-id".into()]).is_none());
        let unknown = [
            HOST_FLAG.into(),
            instance.to_string().into(),
            LANGUAGE_FLAG.into(),
            "xx".into(),
        ];
        assert_eq!(host_launch(unknown).unwrap().language, None);
    }

    #[test]
    fn names_a_short_socket_per_account_and_refuses_one_too_long() {
        let instance = InstanceId::generate();
        let path = socket_path(Path::new("/Users/a/run"), instance).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(is_socket_name(name), "{name}");
        assert!(!is_socket_name("cm.sock"));
        assert!(!is_socket_name("desktop-1234567.sock"));
        assert!(!is_socket_name("desktop-1234567z.sock"));
        let long = PathBuf::from(format!("/{}", "x".repeat(90)));
        assert!(socket_path(&long, instance).is_none());
    }
}
