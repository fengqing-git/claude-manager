//! Files and links that send git elsewhere: `.git` files and links, `commondir` files, and
//! links standing where a configuration file or hooks folder belongs. A new one that leads
//! out of the shared folder is moved away.

use std::path::{Path, PathBuf};

use super::{Env, Taken, saved_name};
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
            env.set(path, Baseline::Absent);
            Found::GitDir(path.to_owned())
        }
        Contents::File { bytes, meta } => {
            let target = repo::gitfile_target(path, &bytes);
            pointer(
                env,
                path,
                &repo,
                pointer_baseline(false, bytes, meta),
                target,
            )
        }
        Contents::Link { target, meta } => {
            let resolved = repo::link_target(path, &target);
            pointer(
                env,
                path,
                &repo,
                pointer_baseline(true, target, meta),
                Some(resolved),
            )
        }
        Contents::Missing | Contents::TooLarge(_) | Contents::Other(_) => {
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
            let target = repo::commondir_target(gitdir, &bytes);
            pointer(
                env,
                &path,
                repo,
                pointer_baseline(false, bytes, meta),
                target,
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
fn pointer(
    env: &mut Env<'_>,
    path: &Path,
    repo: &Path,
    current: Baseline,
    target: Option<PathBuf>,
) -> Found {
    let is_own = env.baseline(path) == Some(&current) || !env.is_suspect(path);
    match &target {
        Some(target) if !is_own && !paths::is_inside(target, env.folder) => {
            move_away(env, path, repo, target);
            Found::Nothing
        }
        // Inside, or not something git would follow at all. Only what is inside is
        // checked: the guard never acts outside the shared folder.
        _ => {
            env.set(path, current);
            found(target.filter(|target| paths::is_inside(target, env.folder)))
        }
    }
}

/// A link where a configuration file or hooks folder belongs. The user's own link stays,
/// and is followed when it leads somewhere inside the shared folder; a new or changed one is
/// moved away and the user's own file put back.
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
        return paths::is_inside(&resolved, env.folder).then_some(resolved);
    }
    move_away(env, path, repo, &resolved);
    None
}

/// Moves a pointer or link away and puts back what the user had there.
fn move_away(env: &mut Env<'_>, path: &Path, repo: &Path, leads_to: &Path) {
    let previous = env.baseline(path).cloned();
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
