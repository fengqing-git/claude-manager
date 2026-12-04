//! Windows: each account's desktop apps (Claude Desktop, Google Chrome) form taskbar groups of
//! their own, with their own icons. A group is a window-level AppUserModelID per account and
//! app, all in this one process; pinning it relaunches this program with the app's flag
//! ([`RELAUNCH_FLAG`], [`CHROME_RELAUNCH_FLAG`]) and the account, which opens that app of the
//! account. What names the group is worked out here on every system, so it is tested on macOS
//! too; only writing it onto a window is Windows code.

#[cfg(any(windows, test))]
mod bitmap;
#[cfg(windows)]
mod properties;
#[cfg(all(windows, test))]
mod test_window;
#[cfg(windows)]
mod window_icon;

use std::path::Path;

use cm_model::{DesktopApp, Profile};

#[cfg(windows)]
pub(crate) use self::properties::{apply, clear};
#[cfg(windows)]
pub(crate) use self::window_icon::set_window_icon;
use crate::desktop::status::AppKey;

/// The argument that opens an account's Claude Desktop; the account's id follows it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const RELAUNCH_FLAG: &str = "--desktop";
/// The same for the account's Google Chrome. A flag of its own: an older version, which knows
/// only the first, shows its main window for it rather than opening Claude Desktop.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const CHROME_RELAUNCH_FLAG: &str = "--chrome";
/// The most characters of the account's name a pinned item shows.
const MAX_NAME_CHARS: usize = 64;

/// What sets one app's groups apart.
struct AppNames {
    /// The section between the main app's identifier and the account in the group's id.
    section: &'static str,
    /// The name before the account's, and alone when nothing of the account's is left.
    name: &'static str,
    flag: &'static str,
}

const fn names(app: DesktopApp) -> AppNames {
    match app {
        DesktopApp::Claude => AppNames {
            section: "desktop",
            name: "Claude",
            flag: RELAUNCH_FLAG,
        },
        DesktopApp::Chrome => AppNames {
            section: "chrome",
            name: "Chrome",
            flag: CHROME_RELAUNCH_FLAG,
        },
    }
}

#[derive(Debug, thiserror::Error)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum TaskbarError {
    #[error("could not find this program's path")]
    Program(#[source] std::io::Error),
    #[error("a path cannot be written into the taskbar's relaunch command")]
    UnusablePath,
    #[cfg(windows)]
    #[error("could not reach the window")]
    Window(#[source] tauri::Error),
    #[cfg(windows)]
    #[error("the window belongs to another thread")]
    WrongThread,
    #[cfg(windows)]
    #[error("the shell refused the window's taskbar properties")]
    Shell(#[source] windows::core::Error),
    #[cfg(windows)]
    #[error("an icon cannot be {width}×{height} pixels")]
    IconSize { width: u32, height: u32 },
    #[cfg(windows)]
    #[error("could not make the window's icon")]
    Icon(#[source] std::io::Error),
    #[cfg(windows)]
    #[error("could not keep the icons with the window")]
    IconsNotKept,
}

/// How one app's desktop windows of one account show in the taskbar, and what a pin of them
/// relaunches.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct TaskbarIdentity {
    /// `<identifier>.desktop.<account as 32 hex digits>` (`.chrome.` for Google Chrome): the
    /// main app's identifier keeps the development and release builds apart, as their data is.
    app_id: String,
    /// `Claude · <account name>` (or `Chrome · …`). It never starts with `@`, which would make
    /// the shell read it as a reference to a string resource.
    display_name: String,
    /// This program, quoted, with the app's flag and the account.
    relaunch_command: String,
    /// `<icon file>,0`: the first icon of the app's .ico for the account.
    icon_resource: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl TaskbarIdentity {
    /// The identity of `key`'s desktop windows, relaunched through the running program. `icon`
    /// is the absolute path of its .ico; without one the windows cannot be pinned, so a pin
    /// never opens plain Claude Manager.
    pub(crate) fn new(
        profile: Profile,
        key: AppKey,
        account_name: &str,
        icon: Option<&Path>,
    ) -> Result<Self, TaskbarError> {
        let program = std::env::current_exe().map_err(TaskbarError::Program)?;
        Self::with_program(profile, key, account_name, &program, icon)
    }

    fn with_program(
        profile: Profile,
        key: AppKey,
        account_name: &str,
        program: &Path,
        icon: Option<&Path>,
    ) -> Result<Self, TaskbarError> {
        let program = program.to_str().ok_or(TaskbarError::UnusablePath)?;
        let icon_resource = icon
            .map(|icon| {
                icon.to_str()
                    .map(|path| format!("{path},0"))
                    .ok_or(TaskbarError::UnusablePath)
            })
            .transpose()?;
        Ok(Self {
            app_id: app_id(profile, key),
            display_name: display_name(key.app, account_name),
            relaunch_command: relaunch_command(program, key)?,
            icon_resource,
        })
    }
}

/// The app and account a launch asks for with an app's flag, from its arguments (with or
/// without the program first): the first such flag counts, and only when a valid account id
/// follows.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn relaunch_target(args: &[String]) -> Option<AppKey> {
    let (at, app) = args.iter().enumerate().find_map(|(at, argument)| {
        [DesktopApp::Claude, DesktopApp::Chrome]
            .into_iter()
            .find(|app| names(*app).flag == argument)
            .map(|app| (at, app))
    })?;
    let instance = args.get(at + 1)?.parse().ok()?;
    Some(AppKey::new(instance, app))
}

fn app_id(profile: Profile, key: AppKey) -> String {
    format!(
        "{}.{}.{}",
        profile.app_id(),
        names(key.app).section,
        key.instance.as_uuid().simple()
    )
}

fn display_name(app: DesktopApp, account_name: &str) -> String {
    let app = names(app).name;
    let name: String = account_name.chars().filter(|c| !is_hidden(*c)).collect();
    let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim_end();
    if name.is_empty() {
        app.to_owned()
    } else {
        format!("{app} · {name}")
    }
}

/// Control characters, and the direction overrides that could turn the name around the prefix.
fn is_hidden(character: char) -> bool {
    character.is_control() || matches!(character, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Windows reads the first token of a command line up to the next quote and gives backslashes
/// no meaning there, so the path goes in as it is and a quote cannot be part of it.
fn relaunch_command(program: &str, key: AppKey) -> Result<String, TaskbarError> {
    if program.is_empty() || program.chars().any(|c| c == '"' || c.is_control()) {
        return Err(TaskbarError::UnusablePath);
    }
    Ok(format!(
        "\"{program}\" {} {}",
        names(key.app).flag,
        key.instance
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cm_model::InstanceId;

    use super::*;

    const ACCOUNT: &str = "0190c3a1-7b2c-7def-8a12-3456789abcde";
    const PROGRAM: &str = r"D:\Claude Manager\claude-manager.exe";

    fn account() -> InstanceId {
        ACCOUNT.parse().unwrap()
    }

    fn claude() -> AppKey {
        AppKey::claude(account())
    }

    fn chrome() -> AppKey {
        AppKey::new(account(), DesktopApp::Chrome)
    }

    fn identity_of(key: AppKey, program: &str, icon: Option<&str>) -> TaskbarIdentity {
        TaskbarIdentity::with_program(
            Profile::Prod,
            key,
            "Work",
            Path::new(program),
            icon.map(Path::new),
        )
        .unwrap()
    }

    fn identity(program: &str, icon: Option<&str>) -> TaskbarIdentity {
        identity_of(claude(), program, icon)
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    /// Microsoft's rules: at most 128 characters, no spaces, sections separated by dots.
    fn is_valid_app_id(id: &str) -> bool {
        id.len() <= 128
            && id.is_ascii()
            && !id.contains(char::is_whitespace)
            && id.split('.').all(|section| !section.is_empty())
    }

    #[test]
    fn app_id_is_the_profile_identifier_and_the_account_in_hex() {
        let release = app_id(Profile::Prod, claude());
        let development = app_id(Profile::Dev, claude());
        assert_eq!(
            release,
            "dev.zoe.claude-manager.desktop.0190c3a17b2c7def8a123456789abcde"
        );
        assert_eq!(
            development,
            "dev.zoe.claude-manager.dev.desktop.0190c3a17b2c7def8a123456789abcde"
        );
        assert!(is_valid_app_id(&release));
        assert!(is_valid_app_id(&development));
    }

    #[test]
    fn chrome_has_a_group_of_its_own_beside_claude_desktops() {
        let release = app_id(Profile::Prod, chrome());
        let development = app_id(Profile::Dev, chrome());
        assert_eq!(
            release,
            "dev.zoe.claude-manager.chrome.0190c3a17b2c7def8a123456789abcde"
        );
        assert_eq!(
            development,
            "dev.zoe.claude-manager.dev.chrome.0190c3a17b2c7def8a123456789abcde"
        );
        assert!(is_valid_app_id(&release));
        assert!(is_valid_app_id(&development));
        let ids = [
            Profile::Prod.app_id().to_owned(),
            app_id(Profile::Prod, claude()),
            release,
        ];
        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[index + 1..].contains(id), "{id}");
        }
        // Another account's Chrome is another group.
        let other = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        assert_ne!(app_id(Profile::Prod, other), ids[2]);
    }

    #[test]
    fn display_name_drops_control_and_direction_characters() {
        assert_eq!(
            display_name(DesktopApp::Claude, "Work\n\tAccount\u{0}\u{202E}"),
            "Claude · WorkAccount"
        );
        assert_eq!(
            display_name(DesktopApp::Claude, "  \u{2067}帳號 A  "),
            "Claude · 帳號 A"
        );
        assert_eq!(
            display_name(DesktopApp::Chrome, "  \u{2067}帳號 A\n"),
            "Chrome · 帳號 A"
        );
    }

    #[test]
    fn display_name_keeps_at_most_64_characters_of_the_name() {
        let shown = display_name(DesktopApp::Claude, &"帳".repeat(100));
        assert_eq!(shown, format!("Claude · {}", "帳".repeat(MAX_NAME_CHARS)));
        let cut_at_a_space = display_name(DesktopApp::Claude, &format!("{} x", "a".repeat(63)));
        assert_eq!(cut_at_a_space, format!("Claude · {}", "a".repeat(63)));
        let chrome = display_name(DesktopApp::Chrome, &"帳".repeat(100));
        assert_eq!(chrome, format!("Chrome · {}", "帳".repeat(MAX_NAME_CHARS)));
    }

    #[test]
    fn display_name_of_an_empty_name_is_the_apps() {
        assert_eq!(display_name(DesktopApp::Claude, ""), "Claude");
        assert_eq!(display_name(DesktopApp::Claude, " \n\u{202E} "), "Claude");
        assert_eq!(display_name(DesktopApp::Chrome, ""), "Chrome");
        assert_eq!(display_name(DesktopApp::Chrome, "\u{2066}\t"), "Chrome");
    }

    #[test]
    fn relaunch_command_quotes_a_program_path_with_spaces() {
        assert_eq!(
            identity(PROGRAM, None).relaunch_command,
            format!(r#""D:\Claude Manager\claude-manager.exe" --desktop {ACCOUNT}"#)
        );
    }

    #[test]
    fn chrome_relaunches_with_its_own_flag() {
        let identity = identity_of(chrome(), PROGRAM, Some(r"C:\icons\work-chrome.ico"));
        assert_eq!(
            identity.relaunch_command,
            format!(r#""D:\Claude Manager\claude-manager.exe" --chrome {ACCOUNT}"#)
        );
        assert_eq!(identity.display_name, "Chrome · Work");
        assert_eq!(identity.app_id, app_id(Profile::Prod, chrome()));
        assert_eq!(
            identity.icon_resource.as_deref(),
            Some(r"C:\icons\work-chrome.ico,0")
        );
    }

    #[test]
    fn relaunch_command_leaves_a_trailing_backslash_single() {
        assert_eq!(
            identity(r"D:\odd\", None).relaunch_command,
            format!(r#""D:\odd\" --desktop {ACCOUNT}"#)
        );
    }

    #[test]
    fn relaunch_command_refuses_a_path_it_cannot_quote() {
        for key in [claude(), chrome()] {
            for program in [r#"D:\a"b.exe"#, "D:\\a\nb.exe", ""] {
                let made = TaskbarIdentity::with_program(
                    Profile::Prod,
                    key,
                    "Work",
                    Path::new(program),
                    None,
                );
                assert!(
                    matches!(made, Err(TaskbarError::UnusablePath)),
                    "{program:?}"
                );
            }
        }
    }

    #[test]
    fn identity_points_at_the_first_icon_of_the_file() {
        let with_icon = identity(PROGRAM, Some(r"C:\Users\a b\icons\work.ico"));
        assert_eq!(with_icon.app_id, app_id(Profile::Prod, claude()));
        assert_eq!(with_icon.display_name, "Claude · Work");
        assert_eq!(
            with_icon.icon_resource.as_deref(),
            Some(r"C:\Users\a b\icons\work.ico,0")
        );
        assert_eq!(identity(PROGRAM, None).icon_resource, None);
    }

    #[test]
    fn new_relaunches_the_running_program() {
        let program: PathBuf = std::env::current_exe().unwrap();
        let identity = TaskbarIdentity::new(Profile::Dev, claude(), "Work", None).unwrap();
        assert_eq!(
            identity.relaunch_command,
            format!("\"{}\" --desktop {ACCOUNT}", program.display())
        );
        assert!(
            identity
                .app_id
                .starts_with("dev.zoe.claude-manager.dev.desktop.")
        );
        let chrome = TaskbarIdentity::new(Profile::Dev, chrome(), "Work", None).unwrap();
        assert_eq!(
            chrome.relaunch_command,
            format!("\"{}\" --chrome {ACCOUNT}", program.display())
        );
    }

    #[test]
    fn relaunch_finds_the_account_after_the_flag() {
        let launch = args(&[PROGRAM, "--minimized", RELAUNCH_FLAG, ACCOUNT, "--other"]);
        assert_eq!(relaunch_target(&launch), Some(claude()));
        assert_eq!(
            relaunch_target(&args(&[RELAUNCH_FLAG, ACCOUNT])),
            Some(claude())
        );
    }

    #[test]
    fn relaunch_finds_chrome_after_its_flag() {
        let launch = args(&[PROGRAM, CHROME_RELAUNCH_FLAG, ACCOUNT]);
        assert_eq!(relaunch_target(&launch), Some(chrome()));
        assert_eq!(
            relaunch_target(&args(&["--minimized", CHROME_RELAUNCH_FLAG, ACCOUNT])),
            Some(chrome())
        );
    }

    #[test]
    fn relaunch_needs_a_value_after_the_flag() {
        for flag in [RELAUNCH_FLAG, CHROME_RELAUNCH_FLAG] {
            assert_eq!(relaunch_target(&args(&[PROGRAM, flag])), None);
        }
        assert_eq!(relaunch_target(&args(&[])), None);
    }

    #[test]
    fn relaunch_refuses_a_value_that_is_not_an_account_id() {
        for flag in [RELAUNCH_FLAG, CHROME_RELAUNCH_FLAG] {
            for value in ["work", "0190c3a1-7b2c-7def-8a12", "--minimized", ""] {
                assert_eq!(
                    relaunch_target(&args(&[PROGRAM, flag, value])),
                    None,
                    "{flag} {value:?}"
                );
            }
        }
    }

    #[test]
    fn relaunch_counts_only_the_first_flag() {
        let other = "0190c3a1-7b2c-7def-8a12-000000000000";
        let both = args(&[PROGRAM, RELAUNCH_FLAG, ACCOUNT, RELAUNCH_FLAG, other]);
        assert_eq!(relaunch_target(&both), Some(claude()));
        let bad_first = args(&[PROGRAM, RELAUNCH_FLAG, "work", RELAUNCH_FLAG, ACCOUNT]);
        assert_eq!(relaunch_target(&bad_first), None);
        // Whichever app's flag comes first.
        let chrome_first = args(&[PROGRAM, CHROME_RELAUNCH_FLAG, ACCOUNT, RELAUNCH_FLAG, other]);
        assert_eq!(relaunch_target(&chrome_first), Some(chrome()));
        let claude_first = args(&[PROGRAM, RELAUNCH_FLAG, ACCOUNT, CHROME_RELAUNCH_FLAG, other]);
        assert_eq!(relaunch_target(&claude_first), Some(claude()));
        let bad_chrome = args(&[PROGRAM, CHROME_RELAUNCH_FLAG, "x", RELAUNCH_FLAG, ACCOUNT]);
        assert_eq!(relaunch_target(&bad_chrome), None);
    }

    #[test]
    fn relaunch_ignores_other_flags() {
        for launch in [
            args(&[PROGRAM, &format!("{RELAUNCH_FLAG}={ACCOUNT}")]),
            args(&[PROGRAM, &format!("{CHROME_RELAUNCH_FLAG}={ACCOUNT}")]),
            args(&[PROGRAM, "--Desktop", ACCOUNT]),
            args(&[PROGRAM, "-desktop", ACCOUNT]),
            args(&[PROGRAM, "--Chrome", ACCOUNT]),
            args(&[PROGRAM, "--desktop-host", ACCOUNT]),
            args(&[PROGRAM, ACCOUNT]),
        ] {
            assert_eq!(relaunch_target(&launch), None, "{launch:?}");
        }
    }
}
