//! Configuration files: take out dangerous entries the user's own version did not have.

use std::path::Path;

use super::links::{self, Above};
use super::{Env, Owner, Taken, saved_name};
use crate::baseline::Baseline;
use crate::bytes::sha256;
use crate::config::edit::{self, Approved};
use crate::config::parse::{Entry, ParseError, parse};
use crate::config::{self as git_config};
use crate::fsops::{self, Contents};
use crate::quarantine::{ItemKind, Left, Saved};
use crate::rules::Context;

/// Larger files are treated as unreadable; real configuration files are far smaller.
pub(super) const MAX_CONFIG: u64 = 1024 * 1024;

/// What `details` holds when a whole file was replaced.
pub(super) const WHOLE_FILE: &str = "*";

/// Checks one configuration file and returns the dangerous entries it now holds, all of them
/// approved. Where the user's own link sends git instead is guarded for `owner` too.
pub(super) fn check(
    env: &mut Env<'_>,
    path: &Path,
    repo: &Path,
    context: &Context<'_>,
    owner: &Owner,
) -> Vec<Approved> {
    if !env.pass.checked.insert(path.to_owned()) {
        return match env.followed(path, owner) {
            Some(end) => approved(env, &end),
            None => Vec::new(),
        };
    }
    let contents = match fsops::read(path, MAX_CONFIG) {
        Ok(contents) => contents,
        Err(error) => {
            match links::check_above(env, path, repo) {
                Above::Through(resolved) => {
                    return match env.follow_link(path, resolved, owner) {
                        Some(resolved) => check(env, &resolved, repo, context, owner),
                        None => Vec::new(),
                    };
                }
                Above::Handled => {}
                Above::Unknown => {
                    if env.is_suspect(path) {
                        env.failed(repo, path, &error);
                    }
                }
            }
            return approved(env, path);
        }
    };
    match contents {
        Contents::Missing | Contents::Other(_) => {
            env.set(path, Baseline::Absent);
            Vec::new()
        }
        Contents::Link { target, meta } => {
            let resolved = links::check_symlinked(env, path, repo, &target, meta)
                .and_then(|resolved| env.follow_link(path, resolved, owner));
            match resolved {
                Some(resolved) => check(env, &resolved, repo, context, owner),
                None => Vec::new(),
            }
        }
        Contents::TooLarge(meta) => {
            if env.is_suspect(path) {
                replace_whole(env, path, repo, meta.mode, vec![WHOLE_FILE.to_owned()]);
            } else {
                env.set(
                    path,
                    Baseline::BrokenConfig {
                        sha256: String::new(),
                        mode: meta.mode,
                        copy: None,
                    },
                );
            }
            Vec::new()
        }
        Contents::File { bytes, meta } => check_file(env, path, repo, context, &bytes, meta.mode),
    }
}

fn approved(env: &Env<'_>, path: &Path) -> Vec<Approved> {
    match env.baseline(path) {
        Some(Baseline::Config { approved, .. }) => approved.clone(),
        _ => Vec::new(),
    }
}

fn check_file(
    env: &mut Env<'_>,
    path: &Path,
    repo: &Path,
    context: &Context<'_>,
    bytes: &[u8],
    mode: u32,
) -> Vec<Approved> {
    let digest = sha256(bytes);
    let unchanged = match env.baseline(path) {
        Some(Baseline::Config {
            sha256, approved, ..
        }) if *sha256 == digest => Some(approved.clone()),
        Some(Baseline::BrokenConfig { sha256, .. }) if *sha256 == digest => Some(Vec::new()),
        _ => None,
    };
    if let Some(approved) = unchanged {
        env.keep(path);
        return approved;
    }
    let parsed = parse(bytes);
    if !env.is_suspect(path) {
        return adopt(env, path, bytes, mode, &parsed, context);
    }
    if bytes.is_empty() {
        // A program writing it in place empties it first: the user's own version stays known.
        env.keep(path);
        return Vec::new();
    }
    let before = approved(env, path);
    let entries = match parsed {
        Ok(entries) => entries,
        Err(error) => {
            tracing::debug!(%error, path = %path.display(), "git cannot read a changed configuration file");
            replace_whole(env, path, repo, mode, vec![WHOLE_FILE.to_owned()]);
            return approved(env, path);
        }
    };
    let dangerous = git_config::dangerous(&entries, context);
    let plan = edit::plan(&dangerous, &before);
    if plan.is_empty() {
        return adopt(env, path, bytes, mode, &Ok(entries), context);
    }
    let rewritten = plan.apply(bytes);
    if !is_approved(&rewritten, &before, context) {
        // The edit did not come out clean; never leave anything unapproved behind.
        tracing::warn!(path = %path.display(), "falling back to replacing a whole configuration file");
        replace_whole(env, path, repo, mode, plan.names);
        return approved(env, path);
    }
    if let Err(error) = fsops::replace(path, &rewritten, mode) {
        env.failed(repo, path, &error);
        return before;
    }
    let original = saved_name("original");
    env.record(Taken {
        kind: ItemKind::Config,
        repo: repo.to_owned(),
        path: path.to_owned(),
        details: plan.names,
        saved: vec![Saved {
            path: path.to_owned(),
            is_symlink: false,
            mode,
            file: Some(original.clone()),
            target: None,
            left: Left::File {
                sha256: sha256(&rewritten),
            },
        }],
        files: vec![
            (original, bytes.to_vec()),
            (saved_name("rewritten"), rewritten.clone()),
        ],
    });
    adopt(env, path, &rewritten, mode, &parse(&rewritten), context)
}

/// Whether every dangerous entry in `source` is approved.
fn is_approved(source: &[u8], approved: &[Approved], context: &Context<'_>) -> bool {
    parse(source).is_ok_and(|entries| {
        edit::unapproved(&git_config::dangerous(&entries, context), approved).is_empty()
    })
}

/// Makes what is there the baseline and returns its dangerous entries.
fn adopt(
    env: &mut Env<'_>,
    path: &Path,
    bytes: &[u8],
    mode: u32,
    parsed: &Result<Vec<Entry>, ParseError>,
    context: &Context<'_>,
) -> Vec<Approved> {
    let copy = env.blobs.put(bytes);
    let digest = sha256(bytes);
    match parsed {
        Ok(entries) => {
            let approved: Vec<Approved> = git_config::dangerous(entries, context)
                .into_iter()
                .map(|entry| Approved::of(entry, bytes))
                .collect();
            env.set(
                path,
                Baseline::Config {
                    approved: approved.clone(),
                    sha256: digest,
                    mode,
                    copy,
                },
            );
            approved
        }
        Err(_) => {
            env.set(
                path,
                Baseline::BrokenConfig {
                    sha256: digest,
                    mode,
                    copy,
                },
            );
            Vec::new()
        }
    }
}

/// Moves the whole file away and puts the user's own copy back, if there is one.
fn replace_whole(env: &mut Env<'_>, path: &Path, repo: &Path, mode: u32, details: Vec<String>) {
    let previous = match env.baseline(path) {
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
        ) => env.blobs.get(copy).map(|bytes| (bytes, *mode)),
        _ => None,
    };
    let original = match fsops::take(path, MAX_CONFIG) {
        Ok(Contents::File { bytes, .. }) => Some(bytes),
        Ok(Contents::TooLarge(_)) => None,
        Ok(Contents::Missing) => return,
        Ok(other) => {
            env.failed(repo, path, &format!("found {other:?} where a file was"));
            return;
        }
        Err(error) => {
            env.failed(repo, path, &error);
            return;
        }
    };
    let left = match &previous {
        Some((bytes, previous_mode)) => match fsops::place(path, bytes, *previous_mode) {
            Ok(true) => Left::File {
                sha256: sha256(bytes),
            },
            // Something new is already there; its own event brings it here again.
            Ok(false) => Left::Nothing,
            Err(error) => {
                env.failed(repo, path, &error);
                Left::Nothing
            }
        },
        None => Left::Nothing,
    };
    let name = saved_name("original");
    env.record(Taken {
        kind: ItemKind::Config,
        repo: repo.to_owned(),
        path: path.to_owned(),
        details,
        saved: vec![Saved {
            path: path.to_owned(),
            is_symlink: false,
            mode,
            file: original.is_some().then(|| name.clone()),
            target: None,
            left,
        }],
        files: original
            .map(|bytes| vec![(name, bytes)])
            .unwrap_or_default(),
    });
    if previous.is_none() {
        env.set(path, Baseline::Absent);
    }
}
