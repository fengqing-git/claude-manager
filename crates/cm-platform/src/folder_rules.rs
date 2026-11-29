//! Which folders may be shared with accounts. Any folder may, except Claude Manager's own
//! folders and what lies inside them, and folders whose path would cover Linux's own: a shared
//! Mac folder appears in Linux at its own path. Rules apply to canonical paths; Claude Manager's
//! folders compare without regard to case, as on the default macOS volume.

use std::path::{Component, Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FolderRuleViolation {
    #[error("the path must be absolute and canonical")]
    NotCanonical,
    #[error("the path contains a control character")]
    ControlCharacter,
    #[error("{} is one of Claude Manager's own folders, which Linux must never see", .0.display())]
    OwnFolder(PathBuf),
    #[error("inside Linux the folder would cover Linux's own {0}")]
    CoversLinux(&'static str),
}

#[derive(Debug, Clone)]
pub struct FolderRules {
    home: PathBuf,
    protected: Vec<PathBuf>,
}

impl FolderRules {
    /// `protected` lists Claude Manager's own folders: its data and log folders and the folder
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

    /// Checks a canonical path (see [`inspect_folder`](crate::inspect_folder)).
    pub fn check(&self, path: &str) -> Result<(), FolderRuleViolation> {
        if path.chars().any(char::is_control) {
            return Err(FolderRuleViolation::ControlCharacter);
        }
        if !is_canonical(path) {
            return Err(FolderRuleViolation::NotCanonical);
        }
        if let Some(own) = self.protected_holding(Path::new(path)) {
            return Err(FolderRuleViolation::OwnFolder(own.to_owned()));
        }
        if let Some(linux) = cm_model::covered_linux_path(path) {
            return Err(FolderRuleViolation::CoversLinux(linux));
        }
        Ok(())
    }

    /// The protected folder that `path` is or lies inside.
    pub fn protected_holding(&self, path: &Path) -> Option<&Path> {
        let parts = folded(path);
        self.protected
            .iter()
            .find(|protected| starts_with(&parts, &folded(protected)))
            .map(PathBuf::as_path)
    }

    /// Whether `path` strictly contains a protected folder, which Linux then must not see.
    pub fn contains_protected(&self, path: &Path) -> bool {
        let parts = folded(path);
        self.protected.iter().any(|protected| {
            let protected = folded(protected);
            protected.len() > parts.len() && starts_with(&protected, &parts)
        })
    }
}

/// Absolute, without empty, `.`, or `..` segments. Checked on the text because
/// `Path::components` quietly drops `.` segments.
fn is_canonical(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    rest.is_empty()
        || rest
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

/// Normal components, lowercased for comparison.
fn folded(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect()
}

/// Whether `path` equals `prefix` or lies inside it.
fn starts_with(path: &[String], prefix: &[String]) -> bool {
    path.len() >= prefix.len() && path.iter().zip(prefix).all(|(a, b)| a == b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use FolderRuleViolation::*;

    const DATA: &str = "/Users/alice/Library/Application Support/dev.zoe.claude-manager";
    const LOGS: &str = "/Users/alice/Library/Logs/dev.zoe.claude-manager";
    const COMMANDS: &str = "/Users/alice/.local/bin";

    fn rules() -> FolderRules {
        FolderRules::new(
            PathBuf::from("/Users/alice"),
            [DATA, LOGS, COMMANDS].map(PathBuf::from),
        )
    }

    #[test]
    fn shares_any_folder_outside_claude_managers_own() {
        let rules = rules();
        for path in [
            "/Users/alice",
            "/Users",
            "/Users/alice/project",
            "/Users/alice/Library",
            "/Users/alice/Library/Application Support",
            "/Users/alice/Library/Logs",
            "/Users/alice/.ssh",
            "/Users/alice/.aws",
            "/Users/alice/.config",
            "/Users/alice/.claude",
            "/Users/alice/.local",
            "/Users/alice/.local/share",
            "/Users/alice/bin",
            "/Users/alice/.cargo/bin",
            "/Users/alice/.Trash",
            "/Users/bob",
            "/Applications",
            "/Applications/Tool.app",
            "/Library/Preferences",
            "/System/Library",
            "/opt",
            "/opt/homebrew",
            "/private/tmp/x",
            "/private/etc",
            "/private/var/folders/x",
            "/Volumes",
            "/Volumes/External",
            "/cores",
            "/Network/Servers",
            "/Other/place",
            "/Users/alice/Library/Application Support/dev.zoe.claude-manager-old",
            "/Users/alice/.local/binaries",
        ] {
            assert_eq!(rules.check(path), Ok(()), "{path}");
        }
    }

    #[test]
    fn refuses_claude_managers_own_folders_and_what_is_inside() {
        let rules = rules();
        let own = |path: &str| Err(OwnFolder(PathBuf::from(path)));
        let cases: &[(&str, &str)] = &[
            (DATA, DATA),
            (&format!("{DATA}/instances"), DATA),
            (
                "/users/ALICE/library/application support/DEV.ZOE.CLAUDE-MANAGER/x",
                DATA,
            ),
            (LOGS, LOGS),
            (&format!("{LOGS}/daemon"), LOGS),
            (COMMANDS, COMMANDS),
            ("/Users/alice/.LOCAL/Bin/sub", COMMANDS),
        ];
        for (path, expected) in cases {
            assert_eq!(rules.check(path), own(expected), "{path}");
        }
    }

    #[test]
    fn refuses_folders_that_would_cover_linuxs_own() {
        let rules = rules();
        let cases: &[(&str, &str)] = &[
            ("/", "/"),
            ("/usr", "/usr"),
            ("/usr/local/src", "/usr"),
            ("/bin", "/bin"),
            ("/sbin", "/sbin"),
            ("/dev", "/dev"),
            ("/etc", "/etc"),
            ("/var/lib", "/var"),
            ("/tmp/work", "/tmp"),
            ("/home/alice", "/home"),
            ("/mnt", "/mnt/cm"),
            ("/mnt/cm-host/c", "/mnt/cm-host"),
        ];
        for (path, linux) in cases {
            assert_eq!(rules.check(path), Err(CoversLinux(linux)), "{path}");
        }
    }

    #[test]
    fn refuses_paths_that_are_not_canonical_or_hold_control_characters() {
        let rules = rules();
        let cases: &[(&str, FolderRuleViolation)] = &[
            ("/Users/alice/pro\nject", ControlCharacter),
            ("/Users/alice/tab\there", ControlCharacter),
            ("relative/path", NotCanonical),
            ("/Users/alice/project/../.ssh", NotCanonical),
            ("/Users/alice/./project", NotCanonical),
            ("/Users/alice//project", NotCanonical),
            ("/Users/alice/project/", NotCanonical),
        ];
        for (path, expected) in cases {
            assert_eq!(rules.check(path), Err(expected.clone()), "{path}");
        }
    }

    #[test]
    fn knows_which_folders_contain_claude_managers_own() {
        let rules = rules();
        for path in [
            "/",
            "/Users",
            "/Users/alice",
            "/Users/ALICE/library",
            "/Users/alice/.local",
        ] {
            assert!(rules.contains_protected(Path::new(path)), "{path}");
        }
        for path in [
            DATA,
            COMMANDS,
            "/Users/alice/project",
            "/Users/alice/.local/share",
        ] {
            assert!(!rules.contains_protected(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn added_folders_join_the_protected_ones() {
        let commands = PathBuf::from("/Users/alice/tools/bin");
        let rules = rules().with_protected([commands.clone()]);
        assert_eq!(
            rules.check("/Users/alice/Tools/BIN/sub"),
            Err(OwnFolder(commands))
        );
        assert_eq!(rules.check("/Users/alice/tools"), Ok(()));
        assert!(rules.check(DATA).is_err());
    }
}
