//! Which folders may be shared with accounts on Windows: any folder on a drive letter, except
//! Claude Manager's own folders and what lies inside them. Linux sees `<drive>:\…` at
//! `/mnt/cm-host/<drive>/…`, so network paths have no place there.

use std::path::{Component, Path, PathBuf, Prefix};

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FolderRuleViolation {
    #[error("the path must be an absolute path on a drive letter")]
    NotCanonical,
    #[error("the path contains a control character")]
    ControlCharacter,
    #[error("{} is one of Claude Manager's own folders, which Linux must never see", .0.display())]
    OwnFolder(PathBuf),
}

#[derive(Debug, Clone)]
pub struct FolderRules {
    home: PathBuf,
    protected: Vec<PathBuf>,
}

impl FolderRules {
    /// `protected` lists Claude Manager's own folders: its data and log folder and the folder
    /// holding the `claudeN` commands. They and what is inside them are never shared; folders
    /// around them may be, and Linux is then kept from seeing them.
    pub fn new(home: PathBuf, protected: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            home,
            protected: protected.into_iter().collect(),
        }
    }

    /// These rules, also protecting `protected`.
    #[must_use]
    pub fn with_protected(mut self, protected: impl IntoIterator<Item = PathBuf>) -> Self {
        self.protected.extend(protected);
        self
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Claude Manager's own folders, as given.
    pub fn protected(&self) -> &[PathBuf] {
        &self.protected
    }

    pub fn check(&self, path: &str) -> Result<(), FolderRuleViolation> {
        if path.chars().any(char::is_control) {
            return Err(FolderRuleViolation::ControlCharacter);
        }
        if folded(Path::new(path)).is_none() {
            return Err(FolderRuleViolation::NotCanonical);
        }
        if let Some(own) = self.protected_holding(Path::new(path)) {
            return Err(FolderRuleViolation::OwnFolder(own.to_owned()));
        }
        Ok(())
    }

    /// The protected folder that `path` is or lies inside.
    pub fn protected_holding(&self, path: &Path) -> Option<&Path> {
        let parts = folded(path)?;
        self.protected
            .iter()
            .find(|protected| folded(protected).is_some_and(|target| parts.starts_with(&target)))
            .map(PathBuf::as_path)
    }

    /// Whether `path` strictly contains a protected folder, which Linux then must not see.
    pub fn contains_protected(&self, path: &Path) -> bool {
        let Some(parts) = folded(path) else {
            return false;
        };
        self.protected.iter().any(|protected| {
            folded(protected)
                .is_some_and(|target| target.len() > parts.len() && target.starts_with(&parts))
        })
    }
}

/// The drive and the names below it, lowercased; `None` unless an absolute path on a drive
/// letter, with or without the verbatim prefix.
fn folded(path: &Path) -> Option<Vec<String>> {
    if !path.is_absolute() {
        return None;
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                    parts.push(format!("{}:", (drive as char).to_ascii_lowercase()))
                }
                _ => return None,
            },
            Component::RootDir => {}
            Component::Normal(name) => parts.push(name.to_str()?.to_lowercase()),
            _ => return None,
        }
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = r"C:\Users\Alice\AppData\Local\dev.zoe.claude-manager";
    const COMMANDS: &str = r"C:\Users\Alice\.local\bin";

    fn rules() -> FolderRules {
        FolderRules::new(
            PathBuf::from(r"C:\Users\Alice"),
            [PathBuf::from(DATA), PathBuf::from(COMMANDS)],
        )
    }

    #[test]
    fn shares_any_folder_on_a_drive_outside_claude_managers_own() {
        let rules = rules();
        for path in [
            r"D:\test1",
            r"\\?\D:\test1",
            r"C:\",
            r"\\?\C:\",
            r"D:\",
            r"C:\Users",
            r"C:\Users\Alice",
            r"\\?\C:\Users\Alice",
            r"C:\Users\Alice\AppData",
            r"C:\Users\Alice\AppData\Local",
            r"C:\Users\Alice\.ssh",
            r"C:\Users\Alice\.aws",
            r"C:\Users\Alice\.local",
            r"C:\Users\Bob\Documents",
            r"C:\Windows",
            r"C:\Program Files",
            r"c:\users\alice\DOCUMENTS",
            r"C:\Users\Alice\AppData\Local\dev.zoe.claude-manager-old",
        ] {
            assert_eq!(rules.check(path), Ok(()), "{path}");
        }
    }

    #[test]
    fn refuses_claude_managers_own_folders_and_what_is_inside() {
        let rules = rules();
        for (path, own) in [
            (DATA, DATA),
            (
                r"\\?\C:\Users\Alice\AppData\Local\dev.zoe.claude-manager\logs",
                DATA,
            ),
            (r"c:\users\alice\appdata\local\DEV.ZOE.CLAUDE-MANAGER", DATA),
            (COMMANDS, COMMANDS),
            (r"C:\Users\Alice\.LOCAL\BIN\x", COMMANDS),
        ] {
            assert_eq!(
                rules.check(path),
                Err(FolderRuleViolation::OwnFolder(PathBuf::from(own))),
                "{path}"
            );
        }
    }

    #[test]
    fn refuses_network_and_relative_paths_and_control_characters() {
        let rules = rules();
        for path in [
            r"\\server\share",
            r"\\?\UNC\server\share\x",
            r"relative\path",
            r"C:x",
        ] {
            assert_eq!(
                rules.check(path),
                Err(FolderRuleViolation::NotCanonical),
                "{path}"
            );
        }
        assert_eq!(
            rules.check("C:\\a\nb"),
            Err(FolderRuleViolation::ControlCharacter)
        );
    }

    #[test]
    fn knows_which_folders_contain_claude_managers_own() {
        let rules = rules();
        for path in [
            r"C:\",
            r"C:\Users",
            r"\\?\C:\Users\Alice",
            r"C:\Users\Alice\.local",
        ] {
            assert!(rules.contains_protected(Path::new(path)), "{path}");
        }
        for path in [DATA, r"D:\", r"C:\Users\Alice\Documents"] {
            assert!(!rules.contains_protected(Path::new(path)), "{path}");
        }
    }
}
