//! Files and links that send git elsewhere: `.git` files and links, `commondir` files, and
//! links standing where a configuration file or hooks folder belongs. A new one that leads
//! out of the shared folder is moved away.

use std::path::{Path, PathBuf};

use super::outside::{self, Route, Source};
use super::{Env, Taken, bases, saved_name};
use crate::baseline::Baseline;
use crate::bytes::{Bytes, sha256};
use crate::fsops::{self, Contents, Kind, Meta};
use crate::paths;
use crate::quarantine::{ItemKind, Left, Saved};
use crate::repo::{self, MAX_POINTER};

/// The git folder a `.git` entry leads to.
pub(crate) enum Found {
    GitDir(PathBuf),
    Nothing,
}

fn found(target: Option<PathBuf>) -> Found {
    match target {
        Some(target) if repo::is_gitdir(&target) => Found::GitDir(target),
        _ => Found::Nothing,
    }
}

/// Checks a `.git` entry: a folder is used as it is; a `.git` file or link is followed if it
/// stays inside the shared folder (or was the user's own).
pub(super) fn check_dotgit(env: &mut Env<'_>, path: &Path) -> Found {
    let repo = path.parent().unwrap_or(path).to_owned();
    let contents = match fsops::read(path, MAX_POINTER) {
        Ok(contents) => contents,
        Err(error) => {
            if env.is_suspect(path) {
                env.failed(&repo, path, &error);
            }
            return Found::Nothing;
        }
    };
    match contents {
        Contents::Other(meta) if meta.kind == Kind::Directory => {
            outside::forget(env, Source::Pointer(path.to_owned()));
            env.set(path, Baseline::Absent);
            Found::GitDir(path.to_owned())
        }
        Contents::File { bytes, meta } => {
            outside::forget(env, Source::GitDir(path.to_owned()));
            let named = repo::gitfile_named(path, &bytes);
            pointer(
                env,
                path,
                &repo,
                pointer_baseline(false, bytes, meta),
                named,
                true,
            )
        }
        Contents::Link { target, meta } => {
            outside::forget(env, Source::GitDir(path.to_owned()));
            let named = repo::link_named(path, &target).unwrap_or_default();
            pointer(
                env,
                path,
                &repo,
                pointer_baseline(true, target, meta),
                Some(named),
                true,
            )
        }
        Contents::Missing | Contents::TooLarge(_) | Contents::Other(_) => {
            outside::forget(env, Source::GitDir(path.to_owned()));
            outside::forget(env, Source::Pointer(path.to_owned()));
            env.set(path, Baseline::Absent);
            Found::Nothing
        }
    }
}

/// Checks a linked worktree's `commondir` file and returns the common git folder, when git
/// may use it.
pub(super) fn check_commondir(env: &mut Env<'_>, gitdir: &Path, repo: &Path) -> Option<PathBuf> {
    let path = gitdir.join("commondir");
    let found = match fsops::read(&path, MAX_POINTER) {
        Ok(Contents::File { bytes, meta }) => {
            let named = repo::commondir_named(gitdir, &bytes);
            pointer(
                env,
                &path,
                repo,
                pointer_baseline(false, bytes, meta),
                named,
                false,
            )
        }
        Ok(Contents::Link { target, meta }) => {
            check_symlinked(env, &path, repo, &target, meta);
            Found::Nothing
        }
        Ok(_) => {
            env.set(&path, Baseline::Absent);
            Found::Nothing
        }
        Err(error) => {
            if env.is_suspect(&path) {
                env.failed(repo, &path, &error);
            }
            Found::Nothing
        }
    };
    match found {
        Found::GitDir(common) => Some(common),
        Found::Nothing => None,
    }
}

fn pointer_baseline(is_symlink: bool, target: Vec<u8>, meta: Meta) -> Baseline {
    Baseline::Link {
        is_symlink,
        target: Bytes(target),
        mode: meta.mode,
    }
}

/// A pointer may stay when it is the user's own, or when it leads somewhere inside the
/// shared folder: whatever is there gets the same checks. One leading out is moved away.
/// The user's own `.git` file or link leading out stays if the configuration git reads
/// through it can be read; where it sends git back into shared folders is guarded.
fn pointer(
    env: &mut Env<'_>,
    path: &Path,
    repo: &Path,
    current: Baseline,
    named: Option<PathBuf>,
    is_dotgit: bool,
) -> Found {
    let is_own = env.baseline(path) == Some(&current) || !env.is_suspect(path);
    let route = named.map(Route::followed);
    let target = route.as_ref().map(|route| route.leads_to.clone());
    match target {
        Some(target) if !paths::is_inside(&target, env.folder) => {
            if is_own {
                env.set(path, current);
                if is_dotgit && let Some(route) = &route {
                    outside::follow(env, path, repo, route);
                }
            } else {
                move_away(env, path, repo, &target, true);
            }
            Found::Nothing
        }
        // Inside, or not something git would follow at all.
        target => {
            if target.is_some() || is_own {
                env.set(path, current);
            } else {
                // Maybe still being written: the user's own version stays known.
                env.keep(path);
            }
            if is_dotgit {
                outside::forget(env, Source::Pointer(path.to_owned()));
                if let Some(gitdir) = &target {
                    bases::pointed_at(env, gitdir, path);
                }
            }
            found(target)
        }
    }
}

/// A link where a configuration file or hooks folder belongs. The user's own link stays, and
/// where it leads is returned; a new or changed one is moved away and the user's own file put
/// back.
pub(super) fn check_symlinked(
    env: &mut Env<'_>,
    path: &Path,
    repo: &Path,
    target: &[u8],
    meta: Meta,
) -> Option<PathBuf> {
    let resolved = repo::link_target(path, target);
    let current = pointer_baseline(true, target.to_vec(), meta);
    if env.baseline(path) == Some(&current) || !env.is_suspect(path) {
        env.set(path, current);
        return Some(resolved);
    }
    move_away(env, path, repo, &resolved, true);
    None
}

/// What stands above a path the guard could not look at.
pub(super) enum Above {
    /// Nothing the guard deals with: the path itself could not be looked at.
    Unknown,
    /// The user's own link: where git finds the path.
    Through(PathBuf),
    /// A link, dealt with as one in the path's place would be.
    Handled,
}

/// Looks for a link in the shared folder where a folder above `path` belongs: git follows
/// it. As with a link in the place of a configuration file or hooks folder, the user's own
/// stays; a new or changed one is moved away and the user's own put back.
pub(super) fn check_above(env: &mut Env<'_>, path: &Path, repo: &Path) -> Above {
    let Some(parts) = paths::below(path, env.folder) else {
        return Above::Unknown;
    };
    let mut current = env.folder.to_owned();
    for (index, part) in parts.iter().enumerate().take(parts.len().saturating_sub(1)) {
        current.push(part);
        let meta = match fsops::inspect(&current) {
            Ok(Some(meta)) if meta.kind == Kind::Directory => continue,
            Ok(Some(meta)) if meta.kind == Kind::Symlink => meta,
            _ => return Above::Unknown,
        };
        let Ok(Contents::Link { target, .. }) = fsops::read(&current, 0) else {
            return Above::Unknown;
        };
        let rest: PathBuf = parts[index + 1..].iter().collect();
        return match check_symlinked(env, &current, repo, &target, meta) {
            Some(resolved) => Above::Through(resolved.join(rest)),
            None => Above::Handled,
        };
    }
    Above::Unknown
}

/// Takes a pointer out without putting anything back: the guard cannot read the
/// configuration git would read through it.
pub(super) fn take_out(env: &mut Env<'_>, path: &Path, repo: &Path, leads_to: &Path) {
    move_away(env, path, repo, leads_to, false);
}

/// Moves a pointer or link away and, if `restore` is set, puts back what the user had there.
fn move_away(env: &mut Env<'_>, path: &Path, repo: &Path, leads_to: &Path, restore: bool) {
    let previous = env.baseline(path).cloned().filter(|_| restore);
    let (is_symlink, mode, bytes, target) = match fsops::take(path, MAX_POINTER) {
        Ok(Contents::File { bytes, meta }) => (false, meta.mode, Some(bytes), None),
        Ok(Contents::Link { target, meta }) => (true, meta.mode, None, Some(Bytes(target))),
        Ok(Contents::TooLarge(meta)) => (false, meta.mode, None, None),
        Ok(Contents::Missing | Contents::Other(_)) => return,
        Err(error) => {
            env.failed(repo, path, &error);
            return;
        }
    };
    let left = match put_back(env, path, previous.as_ref()) {
        Ok(left) => left,
        Err(error) => {
            env.failed(repo, path, &error);
            Left::Nothing
        }
    };
    if left == Left::Nothing {
        env.set(path, Baseline::Absent);
    }
    let name = saved_name("link");
    env.record(Taken {
        kind: ItemKind::Link,
        repo: repo.to_owned(),
        path: path.to_owned(),
        details: vec![leads_to.display().to_string()],
        saved: vec![Saved {
            path: path.to_owned(),
            is_symlink,
            mode,
            file: bytes.as_ref().map(|_| name.clone()),
            target,
            left,
        }],
        files: bytes.map(|bytes| vec![(name, bytes)]).unwrap_or_default(),
    });
}

fn put_back(env: &Env<'_>, path: &Path, previous: Option<&Baseline>) -> std::io::Result<Left> {
    match previous {
        Some(Baseline::Link {
            is_symlink: true,
            target,
            ..
        }) => Ok(if fsops::place_link(path, &target.0)? {
            Left::Link {
                target: target.clone(),
            }
        } else {
            Left::Nothing
        }),
        Some(Baseline::Link {
            is_symlink: false,
            target,
            mode,
        }) => Ok(if fsops::place(path, &target.0, *mode)? {
            Left::File {
                sha256: sha256(&target.0),
            }
        } else {
            Left::Nothing
        }),
        Some(
            Baseline::Config {
                copy: Some(copy),
                mode,
                ..
            }
            | Baseline::BrokenConfig {
                copy: Some(copy),
                mode,
                ..
            },
        ) => match env.blobs.get(copy) {
            Some(bytes) if fsops::place(path, &bytes, *mode)? => Ok(Left::File {
                sha256: sha256(&bytes),
            }),
            _ => Ok(Left::Nothing),
        },
        _ => Ok(Left::Nothing),
    }
}
