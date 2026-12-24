//! Hooks folders: move new or changed hooks away, putting the user's own version back.

use std::ffi::OsStr;
use std::path::Path;

use super::links::{self, Above};
use super::{Env, Owner, Taken, saved_name};
use crate::baseline::{Baseline, Hook};
use crate::bytes::{Bytes, sha256};
use crate::fsops::{self, Contents, Kind, TEMP_PREFIX};
use crate::quarantine::{ItemKind, Left, Saved};

/// Larger hooks are moved away without a copy.
const MAX_HOOK: u64 = 16 * 1024 * 1024;

/// Whether git could run a file with this name from a hooks folder. Git runs hooks by exact
/// name, so `*.sample` files never run; our own temporary files are left alone too.
fn is_hook_name(name: &OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    !bytes.ends_with(b".sample") && !bytes.starts_with(TEMP_PREFIX.as_bytes())
}

pub(super) fn check(env: &mut Env<'_>, dir: &Path, repo: &Path, owner: &Owner) {
    if !env.pass.checked.insert(dir.to_owned()) {
        env.followed(dir, owner);
        return;
    }
    let meta = match fsops::inspect(dir) {
        Ok(meta) => meta,
        Err(error) => {
            match links::check_above(env, dir, repo) {
                Above::Through(resolved) => {
                    if let Some(resolved) = env.follow_link(dir, resolved, owner) {
                        check(env, &resolved, repo, owner);
                    }
                }
                Above::Handled => {}
                Above::Unknown => {
                    if env.is_suspect(dir) {
                        env.failed(repo, dir, &error);
                    }
                }
            }
            return;
        }
    };
    match meta.map(|meta| meta.kind) {
        Some(Kind::Directory) => check_folder(env, dir, repo),
        Some(Kind::Symlink) => {
            let target = match fsops::read(dir, 0) {
                Ok(Contents::Link { target, .. }) => target,
                _ => return,
            };
            let Some(meta) = meta else { return };
            let resolved = links::check_symlinked(env, dir, repo, &target, meta)
                .and_then(|resolved| env.follow_link(dir, resolved, owner));
            if let Some(resolved) = resolved {
                check(env, &resolved, repo, owner);
            }
        }
        _ => env.set(dir, Baseline::Absent),
    }
}

fn describe(name: &OsStr, contents: &Contents) -> Option<Hook> {
    let name = Bytes(name.as_encoded_bytes().to_vec());
    match contents {
        Contents::File { bytes, meta } => Some(Hook {
            name,
            is_symlink: false,
            mode: meta.mode,
            sha256: sha256(bytes),
            copy: None,
            target: None,
        }),
        Contents::Link { target, meta } => Some(Hook {
            name,
            is_symlink: true,
            mode: meta.mode,
            sha256: sha256(target),
            copy: None,
            target: Some(Bytes(target.clone())),
        }),
        // Too large to hash: never the same as anything approved.
        Contents::TooLarge(meta) => Some(Hook {
            name,
            is_symlink: false,
            mode: meta.mode,
            sha256: String::new(),
            copy: None,
            target: None,
        }),
        Contents::Missing | Contents::Other(_) => None,
    }
}

fn check_folder(env: &mut Env<'_>, dir: &Path, repo: &Path) {
    let entries = match fsops::list(dir) {
        Ok(Some(entries)) => entries,
        Ok(None) => {
            env.set(dir, Baseline::Absent);
            return;
        }
        Err(error) => {
            if env.is_suspect(dir) {
                env.failed(repo, dir, &error);
            }
            return;
        }
    };
    let before = match env.baseline(dir) {
        Some(Baseline::Hooks { hooks }) => hooks.clone(),
        _ => Vec::new(),
    };
    let mut approved = Vec::new();
    let mut taken = Taken {
        kind: ItemKind::Hook,
        repo: repo.to_owned(),
        path: dir.to_owned(),
        details: Vec::new(),
        saved: Vec::new(),
        files: Vec::new(),
    };
    for (name, kind) in entries {
        if !is_hook_name(&name) || !matches!(kind, Kind::File | Kind::Symlink) {
            continue;
        }
        let path = dir.join(&name);
        let contents = match fsops::read(&path, MAX_HOOK) {
            Ok(contents) => contents,
            Err(error) => {
                env.failed(repo, &path, &error);
                continue;
            }
        };
        let Some(mut hook) = describe(&name, &contents) else {
            continue;
        };
        let previous = before.iter().find(|old| old.name == hook.name).cloned();
        if let Some(previous) = previous.as_ref().filter(|old| old.is_same(&hook)) {
            approved.push(previous.clone());
            continue;
        }
        if !env.is_suspect(&path) {
            if let Contents::File { bytes, .. } = &contents {
                hook.copy = env.blobs.put(bytes);
            }
            approved.push(hook);
            continue;
        }
        match move_away(env, &path, previous.as_ref()) {
            Ok(Some((saved, file, restored))) => {
                taken.details.push(name.to_string_lossy().into_owned());
                taken.saved.push(saved);
                taken.files.extend(file);
                approved.extend(restored);
            }
            Ok(None) => {}
            Err(error) => env.failed(repo, &path, &error),
        }
    }
    if !taken.saved.is_empty() {
        env.record(taken);
    }
    env.set(dir, Baseline::Hooks { hooks: approved });
}

type Moved = (Saved, Option<(String, Vec<u8>)>, Option<Hook>);

/// Moves a hook away and puts the user's version back if there was one; returns what was
/// saved and the hook now in its place.
fn move_away(
    env: &mut Env<'_>,
    path: &Path,
    previous: Option<&Hook>,
) -> std::io::Result<Option<Moved>> {
    let (is_symlink, mode, bytes, target) = match fsops::take(path, MAX_HOOK)? {
        Contents::File { bytes, meta } => (false, meta.mode, Some(bytes), None),
        Contents::Link { target, meta } => (true, meta.mode, None, Some(Bytes(target))),
        Contents::TooLarge(meta) => (false, meta.mode, None, None),
        Contents::Missing | Contents::Other(_) => return Ok(None),
    };
    let mut restored = None;
    let mut left = Left::Nothing;
    if let Some(previous) = previous {
        if let Some(target) = previous.target.as_ref().filter(|_| previous.is_symlink) {
            if fsops::place_link(path, &target.0)? {
                left = Left::Link {
                    target: target.clone(),
                };
                restored = Some(previous.clone());
            }
        } else if let Some(bytes) = previous
            .copy
            .as_deref()
            .and_then(|copy| env.blobs.get(copy))
            && fsops::place(path, &bytes, previous.mode)?
        {
            left = Left::File {
                sha256: sha256(&bytes),
            };
            restored = Some(previous.clone());
        }
    }
    let name = saved_name("hook");
    let saved = Saved {
        path: path.to_owned(),
        is_symlink,
        mode,
        file: bytes.as_ref().map(|_| name.clone()),
        target,
        left,
    };
    Ok(Some((saved, bytes.map(|bytes| (name, bytes)), restored)))
}
