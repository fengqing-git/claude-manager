//! Who shares a folder, and what a plugin may share beyond what anyone may
//! (`cm_platform::FolderRules`). A plugin shares only folders inside the person's home folder;
//! the home folder itself, hidden folders and where apps keep their data and what starts
//! programs (`Library`, `AppData`, app packages) stay the person's to share, as do the system's
//! folders, other people's and other disks. Accounts a plugin lets see a folder only read it.
//! The rules read the canonical path the daemon resolved, so links, case, `..`, Windows' short
//! names and `\\?\` are settled before them.

use cm_proto::{ApiError, ClientKind, ErrorCode};

/// Who asks to share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sharer {
    /// The person, in the app, on a phone or with `cm`.
    Person,
    Plugin,
}

impl Sharer {
    pub(crate) fn of(client: ClientKind) -> Self {
        match client {
            ClientKind::Plugin => Self::Plugin,
            ClientKind::Cli | ClientKind::Gui => Self::Person,
        }
    }
}

/// Why a plugin may not share a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    /// The home folder itself, or a folder around it.
    Home,
    /// Not inside the home folder: the system's folders, other people's, other disks.
    OutsideHome,
    /// A hidden folder or one inside one, such as `.ssh`.
    Hidden,
    /// Where apps keep their data and what starts programs.
    AppData,
    /// A path that is not plainly one folder: not canonical, on the network, or a short name.
    NotPlain,
}

impl Refusal {
    fn reason(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::OutsideHome => "outside_home",
            Self::Hidden => "hidden",
            Self::AppData => "app_data",
            Self::NotPlain => "not_plain",
        }
    }
}

/// The error a plugin gets for sharing `path`.
fn forbidden(path: &str, refusal: Refusal) -> ApiError {
    ApiError::new(
        ErrorCode::FolderForbidden,
        "only the person shares this folder",
    )
    .with_param("path", path)
    .with_param("reason", refusal.reason())
}

/// The error a plugin gets for letting an account change a shared folder.
pub(super) fn reads_only(path: &str) -> ApiError {
    ApiError::new(
        ErrorCode::FolderForbidden,
        "only the person lets an account change a shared folder",
    )
    .with_param("path", path)
    .with_param("reason", "reads_only")
}

/// Checks that a plugin may share the canonical `path`, `home` being the person's home folder.
pub(super) fn check(path: &str, home: &str) -> Result<(), ApiError> {
    match refusal(Style::native(), path, home) {
        Some(refusal) => Err(forbidden(path, refusal)),
        None => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Unix,
    Windows,
}

impl Style {
    fn native() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Unix
        }
    }
}

/// Folders right inside the home folder that hold what apps keep, lowercased.
const UNIX_APP_DATA: &[&str] = &["library", "applications"];
const WINDOWS_APP_DATA: &[&str] = &["appdata", "application data", "local settings"];
/// Endings of folders macOS shows as one item: apps and their libraries.
const PACKAGES: &[&str] = &[
    ".app",
    ".photoslibrary",
    ".musiclibrary",
    ".tvlibrary",
    ".bundle",
    ".framework",
];

fn refusal(style: Style, path: &str, home: &str) -> Option<Refusal> {
    let (Some(path), Some(home)) = (names(style, path), names(style, home)) else {
        return Some(Refusal::NotPlain);
    };
    // A home folder at a disk's root or right below it would put the system inside it.
    if home.len() < 2 {
        return Some(Refusal::OutsideHome);
    }
    if path.len() <= home.len() {
        return Some(if home.starts_with(&path) {
            Refusal::Home
        } else {
            Refusal::OutsideHome
        });
    }
    if !path.starts_with(&home) {
        return Some(Refusal::OutsideHome);
    }
    let inside = &path[home.len()..];
    if inside.iter().any(|name| is_hidden(style, name)) {
        return Some(Refusal::Hidden);
    }
    let app_data = match style {
        Style::Unix => UNIX_APP_DATA,
        Style::Windows => WINDOWS_APP_DATA,
    };
    let is_package = |name: &String| {
        PACKAGES
            .iter()
            .any(|ending| name.len() > ending.len() && name.ends_with(ending))
    };
    if app_data.contains(&inside[0].as_str()) || inside.iter().any(is_package) {
        return Some(Refusal::AppData);
    }
    None
}

/// The names of an absolute, plain `path` from its root, lowercased; on Windows the drive
/// comes first. `None` for anything else.
fn names(style: Style, path: &str) -> Option<Vec<String>> {
    match style {
        Style::Unix => {
            let rest = path.strip_prefix('/')?;
            if rest.is_empty() {
                return Some(Vec::new());
            }
            rest.split('/')
                .map(|name| is_plain(name).then(|| name.to_lowercase()))
                .collect()
        }
        Style::Windows => {
            let rest = path.strip_prefix(r"\\?\").unwrap_or(path);
            let mut parts = rest.split(['\\', '/']);
            let drive = match parts.next()?.as_bytes() {
                [letter, b':'] if letter.is_ascii_alphabetic() => letter.to_ascii_lowercase(),
                _ => return None,
            };
            let parts: Vec<&str> = parts.collect();
            let mut names = vec![format!("{}:", char::from(drive))];
            match parts.as_slice() {
                // `C:` alone is the drive's current folder, which may be anywhere.
                [] => return None,
                [""] => {}
                parts => {
                    for part in parts {
                        // Windows drops trailing dots and spaces from names.
                        let name = part.trim_end_matches(['.', ' ']);
                        if !is_plain(name) || name.contains(':') || is_short_name(name) {
                            return None;
                        }
                        names.push(name.to_lowercase());
                    }
                }
            }
            Some(names)
        }
    }
}

fn is_plain(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".."
}

/// An 8.3 name such as `PROGRA~1`: one folder spelled as another.
fn is_short_name(name: &str) -> bool {
    name.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
}

fn is_hidden(style: Style, name: &str) -> bool {
    name.starts_with('.')
        || (style == Style::Windows
            && (name.starts_with('$') || name == "system volume information"))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const MAC_HOME: &str = "/Users/alice";
    const WINDOWS_HOME: &str = r"\\?\C:\Users\Alice";

    fn mac(path: &str) -> Option<Refusal> {
        refusal(Style::Unix, path, MAC_HOME)
    }

    fn windows(path: &str) -> Option<Refusal> {
        refusal(Style::Windows, path, WINDOWS_HOME)
    }

    #[test]
    fn plugins_share_folders_inside_the_home_folder() {
        for path in [
            "/Users/alice/code",
            "/Users/alice/code/project",
            "/Users/alice/Documents/notes",
            "/Users/alice/Desktop",
            "/Users/alice/code/my.library",
        ] {
            assert_eq!(mac(path), None, "{path}");
        }
        for path in [
            r"\\?\C:\Users\Alice\code",
            r"C:\Users\Alice\code\project",
            r"\\?\c:\users\alice\Documents",
            r"c:/users/ALICE/code",
        ] {
            assert_eq!(windows(path), None, "{path}");
        }
    }

    #[test]
    fn the_home_folder_and_the_folders_around_it_stay_the_persons() {
        for path in ["/Users/alice", "/Users", "/"] {
            assert_eq!(mac(path), Some(Refusal::Home), "{path}");
        }
        for path in [
            r"\\?\C:\Users\Alice",
            r"C:\Users\alice",
            r"c:\USERS",
            r"\\?\C:\",
            r"C:\",
        ] {
            assert_eq!(windows(path), Some(Refusal::Home), "{path}");
        }
    }

    #[test]
    fn system_folders_other_peoples_and_other_disks_stay_the_persons() {
        for path in [
            "/System",
            "/Library/LaunchDaemons",
            "/Applications",
            "/usr/local",
            "/etc",
            "/private/etc",
            "/private/var/folders",
            "/opt/homebrew",
            "/Users/bob",
            "/Users/Shared/project",
            "/Users/alicex",
            "/Volumes/Backup/Users/alice",
            "/Volumes/Disk/project",
        ] {
            assert_eq!(mac(path), Some(Refusal::OutsideHome), "{path}");
        }
        for path in [
            r"\\?\C:\Windows",
            r"C:\Windows\System32",
            r"C:\Program Files\App",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\StartUp",
            r"C:\Users\Bob",
            r"C:\Users\Public\Documents",
            r"D:\",
            r"D:\code",
            r"\\?\D:\Users\Alice\code",
        ] {
            assert_eq!(windows(path), Some(Refusal::OutsideHome), "{path}");
        }
    }

    #[test]
    fn hidden_folders_stay_the_persons() {
        for path in [
            "/Users/alice/.ssh",
            "/Users/alice/.aws",
            "/Users/alice/.claude",
            "/Users/alice/.config/gh",
            "/Users/alice/code/project/.git",
        ] {
            assert_eq!(mac(path), Some(Refusal::Hidden), "{path}");
        }
        for path in [
            r"C:\Users\Alice\.ssh",
            r"\\?\C:\Users\Alice\.claude",
            r"C:\Users\Alice\$Recycle.Bin",
            r"C:\Users\Alice\System Volume Information",
        ] {
            assert_eq!(windows(path), Some(Refusal::Hidden), "{path}");
        }
    }

    #[test]
    fn what_apps_keep_and_what_starts_programs_stay_the_persons() {
        for path in [
            "/Users/alice/Library",
            "/Users/alice/library/LaunchAgents",
            "/Users/alice/Library/Application Support/Some App",
            "/Users/alice/Applications",
            "/Users/alice/Applications/Tool.app",
            "/Users/alice/Pictures/Photos Library.photoslibrary",
            "/Users/alice/code/Tool.app/Contents",
        ] {
            assert_eq!(mac(path), Some(Refusal::AppData), "{path}");
        }
        for path in [
            r"C:\Users\Alice\AppData",
            r"\\?\C:\Users\Alice\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
            r"c:\users\alice\appdata\local",
            r"C:\Users\Alice\Application Data",
            r"C:\Users\Alice\AppData.\Local",
        ] {
            assert_eq!(windows(path), Some(Refusal::AppData), "{path}");
        }
    }

    #[test]
    fn paths_that_could_lead_elsewhere_are_refused() {
        for path in [
            "",
            "code",
            "Users/alice/code",
            "/Users/alice/code/../.ssh",
            "/Users/alice/./code",
            "/Users/alice//code",
            "/Users/alice/code/",
        ] {
            assert_eq!(mac(path), Some(Refusal::NotPlain), "{path:?}");
        }
        for path in [
            r"C:",
            r"C:Users\Alice\code",
            r"\Users\Alice\code",
            r"\\server\share\code",
            r"\\?\UNC\server\share\code",
            r"C:\Users\Alice\code\..\.ssh",
            r"C:\Users\Alice\DOCUME~1",
            r"C:\PROGRA~1\App",
            r"C:\Users\Alice\code:stream",
            r"\\.\C:\Users\Alice\code",
            r"C:\Users\Alice\code\...",
            r"C:\Users\Alice\code\. ",
            r"C:\Users\Alice\.. \.ssh",
        ] {
            assert_eq!(windows(path), Some(Refusal::NotPlain), "{path:?}");
        }
    }

    #[test]
    fn a_home_folder_at_a_disks_root_shares_nothing() {
        assert_eq!(
            refusal(Style::Unix, "/Users/alice/code", "/"),
            Some(Refusal::OutsideHome)
        );
        assert_eq!(
            refusal(Style::Unix, "/home/code", "/home"),
            Some(Refusal::OutsideHome)
        );
        assert_eq!(
            refusal(Style::Windows, r"C:\code", r"C:\"),
            Some(Refusal::OutsideHome)
        );
        assert_eq!(
            refusal(Style::Unix, "/Users/alice/code", "relative/home"),
            Some(Refusal::NotPlain)
        );
    }

    #[test]
    fn refusals_name_their_reason_and_path() {
        let (inside, home) = if cfg!(windows) {
            (r"\\?\C:\Users\Alice\code", r"\\?\C:\Users\Alice")
        } else {
            ("/Users/alice/code", "/Users/alice")
        };
        assert!(check(inside, home).is_ok());
        let error = check(home, home).unwrap_err();
        assert_eq!(error.code, ErrorCode::FolderForbidden);
        assert_eq!(error.param("reason"), Some("home"));
        assert_eq!(error.param("path"), Some(home));
        assert_eq!(reads_only(inside).param("reason"), Some("reads_only"));
    }

    #[test]
    fn only_plugins_share_as_plugins() {
        assert_eq!(Sharer::of(ClientKind::Plugin), Sharer::Plugin);
        assert_eq!(Sharer::of(ClientKind::Gui), Sharer::Person);
        assert_eq!(Sharer::of(ClientKind::Cli), Sharer::Person);
    }
}
