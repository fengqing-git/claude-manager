//! The user's global git configuration can point every repository at hooks or configuration
//! kept in a shared folder. Those apply on the Mac whatever repository git runs in, so they
//! are guarded like a repository's own.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::config::parse::parse;
use crate::config::value::expand_path;
use crate::config::{includes, values};
use crate::paths;

const MAX_FILE: u64 = 1024 * 1024;
const MAX_DEPTH: usize = 10;

/// Paths from the global configuration, each with the file that names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GlobalPaths {
    pub(crate) config_files: Vec<(PathBuf, PathBuf)>,
    pub(crate) hooks_dirs: Vec<(PathBuf, PathBuf)>,
}

/// The global configuration files git reads for this user.
pub(crate) fn global_files(home: &Path) -> Vec<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    vec![home.join(".gitconfig"), xdg.join("git/config")]
}

/// Reads the global configuration (and what it includes) for hooks folders, template
/// folders, and included files. Relative hooks and template paths depend on where git runs,
/// so only absolute ones (and `~/`) count.
pub(crate) fn read(home: &Path, files: &[PathBuf]) -> GlobalPaths {
    let mut found = GlobalPaths::default();
    let mut seen = BTreeSet::new();
    let mut queue: VecDeque<(PathBuf, usize)> =
        files.iter().map(|file| (file.clone(), 0)).collect();
    while let Some((file, depth)) = queue.pop_front() {
        if !seen.insert(file.clone()) {
            continue;
        }
        let bytes = match std::fs::metadata(&file) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_FILE => match std::fs::read(&file) {
                Ok(bytes) => bytes,
                Err(_) => continue,
            },
            _ => continue,
        };
        let Ok(entries) = parse(&bytes) else {
            continue;
        };
        for value in values(&entries, b"core.hookspath") {
            if let Some(dir) = absolute(value, home) {
                found.hooks_dirs.push((dir, file.clone()));
            }
        }
        for value in values(&entries, b"init.templatedir") {
            if let Some(dir) = absolute(value, home) {
                found.hooks_dirs.push((dir.join("hooks"), file.clone()));
                found.config_files.push((dir.join("config"), file.clone()));
            }
        }
        for target in includes(&entries, &file, home) {
            let target = paths::normalize(&target);
            found.config_files.push((target.clone(), file.clone()));
            if depth < MAX_DEPTH {
                queue.push_back((target, depth + 1));
            }
        }
    }
    found
}

fn absolute(value: &[u8], home: &Path) -> Option<PathBuf> {
    let raw = crate::path_text::decode(value).ok()?;
    if !(Path::new(raw).is_absolute() || value.starts_with(b"~/")) {
        return None;
    }
    expand_path(value, home, home).map(|path| paths::normalize(&path))
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

    #[test]
    #[cfg(unix)]
    fn follows_the_global_configuration_to_hooks_templates_and_includes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::write(
            home.join(".gitconfig"),
            "[core]\n\thooksPath = ~/Dev/hooks\n[include]\n\tpath = Dev/extra.gitconfig\n",
        )
        .unwrap();
        std::fs::create_dir(home.join("Dev")).unwrap();
        std::fs::write(
            home.join("Dev/extra.gitconfig"),
            "[init]\n\ttemplateDir = /opt/templates\n[core]\n\thooksPath = relative\n",
        )
        .unwrap();
        let found = read(&home, &[home.join(".gitconfig")]);
        let gitconfig = home.join(".gitconfig");
        let extra = home.join("Dev/extra.gitconfig");
        assert_eq!(
            found.hooks_dirs,
            [
                (home.join("Dev/hooks"), gitconfig.clone()),
                (PathBuf::from("/opt/templates/hooks"), extra.clone()),
            ]
        );
        assert_eq!(
            found.config_files,
            [
                (extra.clone(), gitconfig),
                (PathBuf::from("/opt/templates/config"), extra),
            ]
        );
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    #[test]
    fn recognizes_drive_paths_and_keeps_relative_paths_out_of_global_hooks() {
        let home = Path::new("C:/Users/test");
        assert_eq!(
            absolute(b"C:/shared/hooks", home),
            Some(PathBuf::from("C:/shared/hooks"))
        );
        assert_eq!(
            absolute(b"~/hooks", home),
            Some(PathBuf::from("C:/Users/test/hooks"))
        );
        assert_eq!(absolute(b"relative/hooks", home), None);
    }
}
