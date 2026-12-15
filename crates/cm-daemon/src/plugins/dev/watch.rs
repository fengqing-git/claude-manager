//! Noticing changes in a plugin's folder: it is looked at twice a second, and a change counts
//! once the folder stayed as it is for [`DEV_RELOAD_QUIET_MS`], so saving several files builds
//! once. Build output, dependencies and hidden folders (`target/`, `node_modules/`, `.git/`) are
//! not looked at; cm-plugin builds on a copy and never writes into the folder.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use cm_proto::DEV_RELOAD_QUIET_MS;

/// How often the folder is looked at.
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(500);
/// The most files looked at in one folder; a folder with more is watched by its first ones.
const MAX_FILES: usize = 20_000;
/// Folders never looked into.
const IGNORED: [&str; 2] = ["target", "node_modules"];

pub(crate) fn quiet() -> Duration {
    Duration::from_millis(DEV_RELOAD_QUIET_MS)
}

/// What the folder holds now, as one number: every file's path, size and time of change.
/// `None` when the folder can't be read.
pub(crate) fn fingerprint(folder: &Path) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    let mut stack = vec![folder.to_path_buf()];
    let mut seen = 0_usize;
    std::fs::read_dir(folder).ok()?;
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if !IGNORED.contains(&name.as_ref()) {
                    stack.push(entry.path());
                }
                continue;
            }
            seen += 1;
            if seen > MAX_FILES {
                return Some(hasher.finish());
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            entry.path().hash(&mut hasher);
            metadata.len().hash(&mut hasher);
            metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|since| since.as_nanos())
                .hash(&mut hasher);
        }
    }
    Some(hasher.finish())
}

/// Follows a folder's fingerprint, and says when a change has settled.
#[derive(Debug)]
pub(crate) struct Settling {
    /// What the last change that counted left, or what was there at the start.
    settled: Option<u64>,
    /// A change seen, and since when it is as it is.
    changing: Option<(Option<u64>, Duration)>,
}

impl Settling {
    pub(crate) fn new(now: Option<u64>) -> Self {
        Self {
            settled: now,
            changing: None,
        }
    }

    /// Takes the fingerprint seen at `elapsed`, time since some fixed moment; true once a
    /// change stayed the same for `quiet`.
    pub(crate) fn look(&mut self, now: Option<u64>, elapsed: Duration, quiet: Duration) -> bool {
        if now == self.settled {
            self.changing = None;
            return false;
        }
        match self.changing {
            Some((seen, since)) if seen == now => {
                if elapsed.saturating_sub(since) >= quiet {
                    self.settled = now;
                    self.changing = None;
                    return true;
                }
                false
            }
            _ => {
                self.changing = Some((now, elapsed));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Duration = Duration::from_millis(1000);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_change_counts_once_after_the_folder_is_quiet() {
        let mut settling = Settling::new(Some(1));
        assert!(!settling.look(Some(1), ms(0), QUIET));
        assert!(!settling.look(Some(2), ms(500), QUIET));
        assert!(!settling.look(Some(3), ms(1000), QUIET), "still changing");
        assert!(!settling.look(Some(3), ms(1500), QUIET));
        assert!(settling.look(Some(3), ms(2000), QUIET));
        assert!(!settling.look(Some(3), ms(2500), QUIET), "only once");
        assert!(!settling.look(Some(3), ms(9000), QUIET));
    }

    #[test]
    fn a_change_undone_before_it_settles_does_not_count() {
        let mut settling = Settling::new(Some(1));
        assert!(!settling.look(Some(2), ms(0), QUIET));
        assert!(!settling.look(Some(1), ms(500), QUIET));
        assert!(!settling.look(Some(1), ms(5000), QUIET));
    }

    #[test]
    fn changes_files_but_not_build_output_or_hidden_folders() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn a() {}").unwrap();
        let before = fingerprint(root);
        for ignored in ["target/debug/x", "node_modules/a/index.js", ".git/HEAD"] {
            let path = root.join(ignored);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
        }
        assert_eq!(fingerprint(root), before);
        std::fs::write(root.join("src/lib.rs"), "fn a() { 1; }").unwrap();
        assert_ne!(fingerprint(root), before);
        assert_eq!(fingerprint(&root.join("gone")), None);
    }
}
