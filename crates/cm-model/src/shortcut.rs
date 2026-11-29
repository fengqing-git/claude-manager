use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::validation::{ParseEnumError, ValidationError};

const MAX_PATH_LEN: usize = 1024;
/// On Windows the user's `PATH` variable takes the place of a shell startup file.
const WINDOWS_USER_PATH: &str = r"HKEY_CURRENT_USER\Environment\Path";

/// The terminal commands as installed: `cm` plus one `claudeN` link per account, all in one
/// folder. Absent until the user installs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ShortcutPreferences {
    /// The folder holding the links.
    pub dir: String,
    /// What the manager command is called.
    pub name_for_cm: ManagerName,
    /// The shell startup file where Claude Manager added `dir` to `PATH`, if it did.
    #[serde(default)]
    pub rc_file: Option<String>,
    /// Claude Manager created `rc_file`, so it deletes the file again once its block is the
    /// only thing removed from it.
    #[serde(default)]
    pub rc_file_created: bool,
    /// The `cm` program the links pointed at when they were made. A link to it is Claude
    /// Manager's own even after the app moved away from there.
    #[serde(default)]
    pub program: Option<String>,
}

impl ShortcutPreferences {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let rc_file_ok = self
            .rc_file
            .as_deref()
            .is_none_or(|file| file == WINDOWS_USER_PATH || is_plain_absolute_path(file));
        let program_ok = self.program.as_deref().is_none_or(is_plain_absolute_path);
        if !is_plain_absolute_path(&self.dir) || !rc_file_ok || !program_ok {
            return Err(ValidationError::Preference("shortcuts"));
        }
        Ok(())
    }
}

/// A Unix path from `/`, or a Windows path from a drive letter such as `C:\`.
fn is_plain_absolute_path(path: &str) -> bool {
    let is_rooted = path.starts_with('/')
        || matches!(path.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic());
    is_rooted && path.len() <= MAX_PATH_LEN && !path.chars().any(char::is_control)
}

/// The name of the manager command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ManagerName {
    #[serde(rename = "cm")]
    Cm,
    /// Used when another program, alias, or function already answers to `cm`.
    #[serde(rename = "claude-manager")]
    ClaudeManager,
}

impl ManagerName {
    pub const ALL: [ManagerName; 2] = [Self::Cm, Self::ClaudeManager];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cm => "cm",
            Self::ClaudeManager => "claude-manager",
        }
    }
}

impl FromStr for ManagerName {
    type Err = ParseEnumError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|name| name.as_str() == text)
            .ok_or_else(|| ParseEnumError {
                kind: "manager command name",
                value: text.to_owned(),
            })
    }
}

impl fmt::Display for ManagerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(dir: &str, rc_file: Option<&str>) -> ShortcutPreferences {
        ShortcutPreferences {
            dir: dir.to_owned(),
            name_for_cm: ManagerName::Cm,
            rc_file: rc_file.map(str::to_owned),
            rc_file_created: false,
            program: None,
        }
    }

    #[test]
    fn accepts_windows_drive_paths_and_the_user_path_variable() {
        let mut windows = installed(
            r"C:\Users\a\.local\bin",
            Some(r"HKEY_CURRENT_USER\Environment\Path"),
        );
        windows.program = Some(r"D:\Claude Manager\cm.exe".to_owned());
        assert!(windows.validate().is_ok());
        for dir in [
            r"C:",
            r"C:relative",
            r"\\server\share\bin",
            r"\\?\C:\bin",
            r"1:\bin",
        ] {
            assert!(installed(dir, None).validate().is_err(), "{dir}");
        }
        assert!(
            installed("/Users/a/bin", Some(r"HKEY_CURRENT_USER\Environment"))
                .validate()
                .is_err()
        );
        assert!(installed("C:\\Users\\a\\b\nin", None).validate().is_err());
    }

    #[test]
    fn accepts_absolute_paths_only() {
        assert!(
            installed("/Users/a/.local/bin", Some("/Users/a/.zshrc"))
                .validate()
                .is_ok()
        );
        assert!(installed("/Users/a/.local/bin", None).validate().is_ok());
        assert!(installed("relative/bin", None).validate().is_err());
        assert!(
            installed("/Users/a/bin", Some(".zshrc"))
                .validate()
                .is_err()
        );
        assert!(installed("/Users/a/b\nin", None).validate().is_err());
        assert!(
            installed(&format!("/{}", "x".repeat(1100)), None)
                .validate()
                .is_err()
        );
    }

    #[test]
    fn manager_names_round_trip() {
        let json = serde_json::to_string(&ManagerName::ClaudeManager).unwrap();
        assert_eq!(json, "\"claude-manager\"");
        assert_eq!("cm".parse::<ManagerName>().unwrap(), ManagerName::Cm);
        assert!("CM".parse::<ManagerName>().is_err());
        let stored: ShortcutPreferences =
            serde_json::from_str(r#"{"dir":"/Users/a/.local/bin","nameForCm":"cm"}"#).unwrap();
        assert_eq!(stored, installed("/Users/a/.local/bin", None));
    }
}
