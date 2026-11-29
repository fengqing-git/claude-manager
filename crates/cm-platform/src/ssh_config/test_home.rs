//! A temporary home folder for the tests that write files.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use cm_model::Profile;
use tempfile::TempDir;

use super::fixtures::{PROGRAM, host};
use super::{SshConfigFiles, SshHost};

/// The block as it is written into a file with plain line feeds.
pub(super) const BLOCK: &str =
    "# >>> claude-manager >>>\nInclude claude-manager.d/config\n# <<< claude-manager <<<\n";

pub(super) struct Home {
    pub dir: TempDir,
    pub files: SshConfigFiles,
}

impl Home {
    pub(super) fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let files = SshConfigFiles::new(dir.path(), Profile::Prod);
        Self { dir, files }
    }

    /// A home folder that already has `~/.ssh/config` holding `contents`.
    pub(super) fn with_config(contents: &[u8]) -> Self {
        let home = Self::new();
        fs::create_dir(home.path(".ssh")).unwrap();
        fs::write(home.files.user_config(), contents).unwrap();
        home
    }

    pub(super) fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    pub(super) fn config(&self) -> Vec<u8> {
        fs::read(self.files.user_config()).unwrap()
    }

    /// Writes the managed folder for `aliases` and includes it.
    pub(super) fn turn_on(&self, aliases: &[&str]) {
        let hosts: Vec<SshHost> = aliases.iter().map(|alias| host(alias, PROGRAM)).collect();
        self.files.write_hosts(&hosts).unwrap();
        self.files.add_include().unwrap();
    }
}

pub(super) fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

/// The names in `dir`, sorted.
pub(super) fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
