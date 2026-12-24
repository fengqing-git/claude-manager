//! Which relative `core.hooksPath` values in the global configuration are the user's own: every
//! repository's hooks may run from those, so they stay in use while an account changes them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Core, Folder};
use crate::baseline::Baseline;
use crate::bytes::Bytes;
use crate::check::outside::Route;
use crate::check::{MAX_LINKS, is_changed_since};
use crate::fsops::{self, Contents};
use crate::global::{self, GlobalPaths};
use crate::{paths, repo};

/// The values in `found`, the configuration as read now, and in the baselines of its files, that
/// no account wrote. In files outside shared folders, which no account can change, that is all of
/// them. In shared folders, it is what the files' baselines approve, which the records keep
/// across restarts, or all of a file that has none yet and did not change since an account could
/// change it. Files reached through the user's own links count as well.
pub(super) fn hooks(core: &Core, found: &GlobalPaths) -> Vec<(Vec<u8>, PathBuf)> {
    let files: BTreeSet<&PathBuf> = found
        .config_files
        .iter()
        .chain(&core.global.config_files)
        .map(|(file, _)| file)
        .collect();
    let mut own = Vec::new();
    for file in files {
        if let Some(end) = behind_own_links(core, file) {
            let values = values(core, found, file, &end);
            own.extend(values.into_iter().map(|value| (value, file.clone())));
        }
    }
    own
}

/// The user's own values in `file`, which the user's own links take to `end`.
fn values(core: &Core, found: &GlobalPaths, file: &Path, end: &Path) -> Vec<Vec<u8>> {
    let mut known = baselines(core, end);
    if known.is_empty() && holding(core, end).next().is_some() {
        // A link may spell it otherwise than the disk does, which is how the records have it.
        known = baselines(core, &repo::resolve(end));
    }
    if !known.is_empty() {
        return known
            .into_iter()
            .filter_map(|baseline| match baseline {
                Baseline::Config { approved, .. } => Some(approved),
                _ => None,
            })
            .flatten()
            .filter(|entry| entry.name.0 == b"core.hookspath")
            .filter_map(|entry| entry.value.as_ref())
            .filter(|Bytes(value)| global::is_relative(value))
            .map(|Bytes(value)| value.clone())
            .collect();
    }
    let read = if end == file {
        found
            .relative_hooks
            .iter()
            .filter(|(_, from)| from == file)
            .map(|(value, _)| value.clone())
            .collect()
    } else {
        // `found` may come through an account's link in the place of the user's.
        global::relative_hooks(end)
    };
    // After reading, so that a change meanwhile shows.
    if is_suspect(core, end) {
        Vec::new()
    } else {
        read
    }
}

/// The guarded folders `path` is in.
fn holding<'a>(core: &'a Core, path: &Path) -> impl Iterator<Item = &'a Folder> {
    core.folders
        .values()
        .filter(move |folder| paths::is_inside(path, &folder.record.path))
}

/// What the records of those have for `path`.
fn baselines<'a>(core: &'a Core, path: &Path) -> Vec<&'a Baseline> {
    holding(core, path)
        .filter_map(|folder| folder.record.files.get(path))
        .collect()
}

/// Whether an account may have changed what is at `path`.
fn is_suspect(core: &Core, path: &Path) -> bool {
    holding(core, path).any(|folder| {
        let epoch = folder.record.epoch.as_ref();
        let since = epoch.map(|epoch| SystemTime::from(epoch.since));
        is_changed_since(path, &folder.record.path, since)
    })
}

/// Where the user's own links in shared folders, and any outside them, take `file`; `None` when
/// an account's link is on the way.
fn behind_own_links(core: &Core, file: &Path) -> Option<PathBuf> {
    let shared: Vec<PathBuf> = core.folders.keys().cloned().collect();
    let mut path = paths::normalize(file);
    for _ in 0..MAX_LINKS {
        match first_link(core, &path) {
            Link::None => return Some(path),
            Link::Own(next) => path = Route::outside(next, &shared).leads_to,
            Link::Accounts => return None,
        }
    }
    None
}

enum Link {
    None,
    /// Where the path goes on.
    Own(PathBuf),
    Accounts,
}

/// The first link in a shared folder at `path` or above it.
fn first_link(core: &Core, path: &Path) -> Link {
    let mut above: Vec<&Path> = path.ancestors().collect();
    above.reverse();
    for here in above {
        if holding(core, here).all(|folder| folder.record.path == here) {
            continue;
        }
        let is_link = matches!(
            fsops::inspect(here),
            Ok(Some(meta)) if meta.kind == fsops::Kind::Symlink
        );
        let known = baselines(core, here);
        let recorded = known.iter().find_map(|baseline| match baseline {
            Baseline::Link {
                is_symlink: true,
                target,
                ..
            } => Some(target.0.clone()),
            _ => None,
        });
        let target = if is_link && !is_suspect(core, here) {
            match fsops::read(here, 0) {
                Ok(Contents::Link { target, .. }) => Some(target),
                _ => recorded,
            }
        } else {
            recorded
        };
        if let Some(target) = target {
            let Some(named) = repo::link_named(here, &target) else {
                return Link::Accounts;
            };
            let rest = path.strip_prefix(here).unwrap_or(Path::new(""));
            return Link::Own(paths::normalize(&named.join(rest)));
        }
        // Unless what the user has there is no link, whatever an account put in its place.
        if is_link
            && known
                .iter()
                .all(|baseline| matches!(baseline, Baseline::Absent))
        {
            return Link::Accounts;
        }
    }
    Link::None
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::os::unix::fs::symlink;

    use super::*;
    use crate::engine::testing::guard;
    use crate::engine::{Desired, ScanRequest, apply, work};

    fn link(link: &Path, target: impl AsRef<Path>) {
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(target, link).unwrap();
    }

    /// The user's own values as a guard that starts again finds them, when an account wrote
    /// others meanwhile to the user's `real/gitconfig` in the shared folder. `links` leads git
    /// there from the home folder.
    fn found_after_a_restart(links: impl Fn(&Path, &Path)) -> Vec<Vec<u8>> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (home, folder) = (root.join("home"), root.join("shared"));
        let file = folder.join("real/gitconfig");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "[core]\n\thooksPath = .githooks\n").unwrap();
        links(&home, &folder);

        let shared = guard(&root);
        let desired = Desired {
            path: folder.clone(),
            writers: vec!["claude1".to_owned()],
        };
        apply(&shared, vec![desired], true);
        let walk = ScanRequest {
            folder: folder.clone(),
            start: folder.clone(),
            is_closing: false,
            is_from_events: false,
        };
        work::scan(&shared, &walk);

        std::fs::write(&file, "[core]\n\thooksPath = .other\n").unwrap();
        let mut core = shared.core();
        core.global = GlobalPaths::default();
        let found = global::read(&home, &core.global_files, &[folder]);
        let own = hooks(&core, &found);
        own.into_iter().map(|(value, _)| value).collect()
    }

    #[test]
    fn a_value_behind_the_users_links_out_and_back_in_is_theirs_after_a_restart() {
        let found = found_after_a_restart(|home, folder| {
            link(&home.join("dots"), folder.join("real"));
            link(
                &folder.join("dotfiles/gitconfig"),
                home.join("dots/gitconfig"),
            );
            link(&home.join(".gitconfig"), folder.join("dotfiles/gitconfig"));
        });
        assert_eq!(found, [b".githooks"]);
    }

    #[test]
    fn a_value_behind_the_users_link_spelled_otherwise_is_theirs_after_a_restart() {
        let found = found_after_a_restart(|home, folder| {
            let is_same = folder.join("REAL").exists();
            // Where the disk tells upper from lower case, the link has to be spelled as it is.
            let name = if is_same { "REAL" } else { "real" };
            link(
                &folder.join("dotfiles/gitconfig"),
                format!("../{name}/gitconfig"),
            );
            link(&home.join(".gitconfig"), folder.join("dotfiles/gitconfig"));
        });
        assert_eq!(found, [b".githooks"]);
    }
}
