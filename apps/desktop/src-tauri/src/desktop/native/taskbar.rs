//! Windows: each account's desktop windows form their own taskbar group with their own icon.
//! The group is a window-level AppUserModelID per account, all in this one process; pinning it
//! relaunches this program with [`RELAUNCH_FLAG`] and the account, which opens that account's
//! desktop app. What names the group is worked out here on every system, so it is tested on
//! macOS too; only writing it onto a window is Windows code.

#[cfg(any(windows, test))]
mod bitmap;
#[cfg(windows)]
mod properties;
#[cfg(all(windows, test))]
mod test_window;
#[cfg(windows)]
mod window_icon;

use std::path::Path;

use cm_model::{InstanceId, Profile};

#[cfg(windows)]
pub(crate) use self::properties::{apply, clear};
#[cfg(windows)]
pub(crate) use self::window_icon::set_window_icon;

/// The argument that opens an account's desktop app; the account's id follows it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const RELAUNCH_FLAG: &str = "--desktop";
/// What sets the group apart from the main app's identifier.
const APP_ID_SECTION: &str = "desktop";
const NAME_PREFIX: &str = "Claude · ";
/// The name when nothing of the account's name is left to show.
const FALLBACK_NAME: &str = "Claude";
/// The most characters of the account's name a pinned item shows.
const MAX_NAME_CHARS: usize = 64;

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

/// How one account's desktop windows show in the taskbar, and what a pin of them relaunches.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct TaskbarIdentity {
    /// `<identifier>.desktop.<account as 32 hex digits>`: the main app's identifier keeps the
    /// development and release builds apart, as their data is.
    app_id: String,
    /// `Claude · <account name>`. It never starts with `@`, which would make the shell read it
    /// as a reference to a string resource.
    display_name: String,
    /// This program, quoted, with [`RELAUNCH_FLAG`] and the account.
    relaunch_command: String,
    /// `<icon file>,0`: the first icon of the account's .ico.
    icon_resource: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl TaskbarIdentity {
    /// The identity of `instance`'s desktop windows, relaunched through the running program.
    /// `icon` is the absolute path of the account's .ico; without one the windows cannot be
    /// pinned, so a pin never opens plain Claude Manager.
    pub(crate) fn new(
        profile: Profile,
        instance: InstanceId,
        account_name: &str,
        icon: Option<&Path>,
    ) -> Result<Self, TaskbarError> {
        let program = std::env::current_exe().map_err(TaskbarError::Program)?;
        Self::with_program(profile, instance, account_name, &program, icon)
    }

    fn with_program(
        profile: Profile,
        instance: InstanceId,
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
            app_id: app_id(profile, instance),
            display_name: display_name(account_name),
            relaunch_command: relaunch_command(program, instance)?,
            icon_resource,
        })
    }
}

/// The account a launch asks for with [`RELAUNCH_FLAG`], from its arguments (with or without
/// the program first): the first such flag counts, and only when a valid account id follows.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn relaunch_instance(args: &[String]) -> Option<InstanceId> {
    let flag = args.iter().position(|argument| argument == RELAUNCH_FLAG)?;
    args.get(flag + 1)?.parse().ok()
}

fn app_id(profile: Profile, instance: InstanceId) -> String {
    format!(
        "{}.{APP_ID_SECTION}.{}",
        profile.app_id(),
        instance.as_uuid().simple()
    )
}

fn display_name(account_name: &str) -> String {
    let name: String = account_name.chars().filter(|c| !is_hidden(*c)).collect();
    let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim_end();
    if name.is_empty() {
        FALLBACK_NAME.to_owned()
    } else {
        format!("{NAME_PREFIX}{name}")
    }
}

/// Control characters, and the direction overrides that could turn the name around the prefix.
fn is_hidden(character: char) -> bool {
    character.is_control() || matches!(character, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Windows reads the first token of a command line up to the next quote and gives backslashes
/// no meaning there, so the path goes in as it is and a quote cannot be part of it.
fn relaunch_command(program: &str, instance: InstanceId) -> Result<String, TaskbarError> {
    if program.is_empty() || program.chars().any(|c| c == '"' || c.is_control()) {
        return Err(TaskbarError::UnusablePath);
    }
    Ok(format!("\"{program}\" {RELAUNCH_FLAG} {instance}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const ACCOUNT: &str = "0190c3a1-7b2c-7def-8a12-3456789abcde";
    const PROGRAM: &str = r"D:\Claude Manager\claude-manager.exe";

    fn account() -> InstanceId {
        ACCOUNT.parse().unwrap()
    }

    fn identity(program: &str, icon: Option<&str>) -> TaskbarIdentity {
        TaskbarIdentity::with_program(
            Profile::Prod,
            account(),
            "Work",
            Path::new(program),
            icon.map(Path::new),
        )
        .unwrap()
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
        let release = app_id(Profile::Prod, account());
        let development = app_id(Profile::Dev, account());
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
    fn display_name_drops_control_and_direction_characters() {
        assert_eq!(
            display_name("Work\n\tAccount\u{0}\u{202E}"),
            "Claude · WorkAccount"
        );
        assert_eq!(display_name("  \u{2067}帳號 A  "), "Claude · 帳號 A");
    }

    #[test]
    fn display_name_keeps_at_most_64_characters_of_the_name() {
        let shown = display_name(&"帳".repeat(100));
        assert_eq!(shown, format!("Claude · {}", "帳".repeat(MAX_NAME_CHARS)));
        let cut_at_a_space = display_name(&format!("{} x", "a".repeat(63)));
        assert_eq!(cut_at_a_space, format!("Claude · {}", "a".repeat(63)));
    }

    #[test]
    fn display_name_of_an_empty_name_is_claude() {
        assert_eq!(display_name(""), "Claude");
        assert_eq!(display_name(" \n\u{202E} "), "Claude");
    }

    #[test]
    fn relaunch_command_quotes_a_program_path_with_spaces() {
        assert_eq!(
            identity(PROGRAM, None).relaunch_command,
            format!(r#""D:\Claude Manager\claude-manager.exe" --desktop {ACCOUNT}"#)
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
        for program in [r#"D:\a"b.exe"#, "D:\\a\nb.exe", ""] {
            let made = TaskbarIdentity::with_program(
                Profile::Prod,
                account(),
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

    #[test]
    fn identity_points_at_the_first_icon_of_the_file() {
        let with_icon = identity(PROGRAM, Some(r"C:\Users\a b\icons\work.ico"));
        assert_eq!(with_icon.app_id, app_id(Profile::Prod, account()));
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
        let identity = TaskbarIdentity::new(Profile::Dev, account(), "Work", None).unwrap();
        assert_eq!(
            identity.relaunch_command,
            format!("\"{}\" --desktop {ACCOUNT}", program.display())
        );
        assert!(
            identity
                .app_id
                .starts_with("dev.zoe.claude-manager.dev.desktop.")
        );
    }

    #[test]
    fn relaunch_finds_the_account_after_the_flag() {
        let launch = args(&[PROGRAM, "--minimized", RELAUNCH_FLAG, ACCOUNT, "--other"]);
        assert_eq!(relaunch_instance(&launch), Some(account()));
        assert_eq!(
            relaunch_instance(&args(&[RELAUNCH_FLAG, ACCOUNT])),
            Some(account())
        );
    }

    #[test]
    fn relaunch_needs_a_value_after_the_flag() {
        assert_eq!(relaunch_instance(&args(&[PROGRAM, RELAUNCH_FLAG])), None);
        assert_eq!(relaunch_instance(&args(&[])), None);
    }

    #[test]
    fn relaunch_refuses_a_value_that_is_not_an_account_id() {
        for value in ["work", "0190c3a1-7b2c-7def-8a12", "--minimized", ""] {
            assert_eq!(
                relaunch_instance(&args(&[PROGRAM, RELAUNCH_FLAG, value])),
                None,
                "{value:?}"
            );
        }
    }

    #[test]
    fn relaunch_counts_only_the_first_flag() {
        let other = "0190c3a1-7b2c-7def-8a12-000000000000";
        let both = args(&[PROGRAM, RELAUNCH_FLAG, ACCOUNT, RELAUNCH_FLAG, other]);
        assert_eq!(relaunch_instance(&both), Some(account()));
        let bad_first = args(&[PROGRAM, RELAUNCH_FLAG, "work", RELAUNCH_FLAG, ACCOUNT]);
        assert_eq!(relaunch_instance(&bad_first), None);
    }

    #[test]
    fn relaunch_ignores_other_flags() {
        for launch in [
            args(&[PROGRAM, &format!("{RELAUNCH_FLAG}={ACCOUNT}")]),
            args(&[PROGRAM, "--Desktop", ACCOUNT]),
            args(&[PROGRAM, "-desktop", ACCOUNT]),
            args(&[PROGRAM, ACCOUNT]),
        ] {
            assert_eq!(relaunch_instance(&launch), None, "{launch:?}");
        }
    }
}
