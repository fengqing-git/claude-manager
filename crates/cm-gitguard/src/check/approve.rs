//! Making what the user put back part of the baseline, so the guard keeps it even while an
//! account can change the folder.

use std::path::{Path, PathBuf};

use super::{Env, Owner};
use crate::baseline::{Baseline, Hook};
use crate::bytes::{Bytes, sha256};
use crate::config::edit::Approved;
use crate::config::parse::parse;
use crate::config::{self as git_config};
use crate::repo;
use crate::rules::Context;

/// The git folder whose rules apply to a configuration file: the folder holding it, or the
/// repository that includes it. None for the global configuration, as when it is checked.
fn gitdir_for(env: &Env<'_>, path: &Path) -> Option<PathBuf> {
    match path.parent() {
        Some(parent) if repo::is_gitdir(parent) => Some(parent.to_owned()),
        _ => env.extras.get(path).and_then(|owners| {
            owners.iter().find_map(|owner| match owner {
                Owner::Repo(owner) => Some(owner.clone()),
                Owner::Global => None,
            })
        }),
    }
}

pub(crate) fn config(env: &mut Env<'_>, path: &Path, bytes: &[u8], mode: u32) {
    let gitdir = gitdir_for(env, path);
    let context = Context {
        gitdir: gitdir.as_deref(),
        folder: env.folder,
        home: env.home,
    };
    let copy = env.blobs.put(bytes);
    let baseline = match parse(bytes) {
        Ok(entries) => Baseline::Config {
            approved: git_config::dangerous(&entries, &context)
                .into_iter()
                .map(|entry| Approved::of(entry, bytes))
                .collect(),
            sha256: sha256(bytes),
            mode,
            copy,
        },
        Err(_) => Baseline::BrokenConfig {
            sha256: sha256(bytes),
            mode,
            copy,
        },
    };
    env.set(path, baseline);
}

pub(crate) fn hook(env: &mut Env<'_>, dir: &Path, hook: Hook) {
    let mut hooks = match env.baseline(dir) {
        Some(Baseline::Hooks { hooks }) => hooks.clone(),
        _ => Vec::new(),
    };
    hooks.retain(|old| old.name != hook.name);
    hooks.push(hook);
    env.set(dir, Baseline::Hooks { hooks });
}

pub(crate) fn file_hook(env: &mut Env<'_>, name: &[u8], bytes: &[u8], mode: u32) -> Hook {
    Hook {
        name: Bytes(name.to_vec()),
        is_symlink: false,
        mode,
        sha256: sha256(bytes),
        copy: env.blobs.put(bytes),
        target: None,
    }
}

pub(crate) fn link_hook(name: &[u8], target: &[u8], mode: u32) -> Hook {
    Hook {
        name: Bytes(name.to_vec()),
        is_symlink: true,
        mode,
        sha256: sha256(target),
        copy: None,
        target: Some(Bytes(target.to_vec())),
    }
}

pub(crate) fn link(env: &mut Env<'_>, path: &Path, is_symlink: bool, target: &[u8], mode: u32) {
    env.set(
        path,
        Baseline::Link {
            is_symlink,
            target: Bytes(target.to_vec()),
            mode,
        },
    );
}
