//! Comparing a repository's guarded files with their baselines. While no account can change
//! the folder (or for files unchanged since one could), what is there becomes the baseline;
//! otherwise anything new or changed that git would act on dangerously is taken out.

pub(crate) mod approve;
mod config;
mod hooks;
mod links;

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use jiff::Timestamp;

use crate::baseline::Baseline;
use crate::blobs::Blobs;
use crate::config::edit::Approved;
use crate::config::value::expand_path;
use crate::fsops;
use crate::item::{Item, Report};
use crate::paths;
use crate::quarantine::{ItemKind, Manifest, Quarantine, Saved};
use crate::repo;
use crate::rules::Context;
use crate::store::Store;

pub(crate) use self::links::Found;

/// How deep `include.path` may nest, as in git.
const MAX_INCLUDE_DEPTH: usize = 10;

/// Everything a check reads and changes, for one folder.
pub(crate) struct Env<'a> {
    pub(crate) folder: &'a Path,
    pub(crate) home: &'a Path,
    /// When an account became able to change the folder; `None` while none can.
    pub(crate) since: Option<SystemTime>,
    pub(crate) accounts: &'a [String],
    pub(crate) files: &'a mut BTreeMap<PathBuf, Baseline>,
    pub(crate) blobs: &'a mut Blobs,
    pub(crate) quarantine: &'a mut Quarantine,
    pub(crate) store: &'a Store,
    pub(crate) reports: &'a mut Vec<Report>,
    /// Guarded paths outside git folders, and the git folders they belong to.
    pub(crate) extras: &'a mut BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    pub(crate) pass: &'a mut Pass,
    pub(crate) is_changed: bool,
}

/// What one round of checks (a batch of events, or a walk) has seen.
#[derive(Debug, Default)]
pub(crate) struct Pass {
    /// Files and folders already checked, so each is checked once.
    pub(crate) checked: HashSet<PathBuf>,
    /// Paths whose baselines were set; the rest are gone after a whole walk.
    pub(crate) touched: HashSet<PathBuf>,
}

/// What a revert saved, before it becomes an item.
pub(crate) struct Taken {
    pub(crate) kind: ItemKind,
    pub(crate) repo: PathBuf,
    pub(crate) path: PathBuf,
    pub(crate) details: Vec<String>,
    pub(crate) saved: Vec<Saved>,
    /// Files to keep in the item's folder, by name.
    pub(crate) files: Vec<(String, Vec<u8>)>,
}

static FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A name for a file kept in an item's folder, unique among items joined together.
pub(crate) fn saved_name(label: &str) -> String {
    let count = FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!("{label}-{nanos:x}-{count}")
}

impl Env<'_> {
    /// Whether what is at `path` counts as an account's change: one could change the folder,
    /// and the path (or a folder above it) changed since then.
    pub(crate) fn is_suspect(&self, path: &Path) -> bool {
        let Some(since) = self.since else {
            return false;
        };
        fsops::last_change(path, self.folder).map_or(true, |changed| changed >= since)
    }

    pub(crate) fn baseline(&self, path: &Path) -> Option<&Baseline> {
        self.files.get(path)
    }

    pub(crate) fn set(&mut self, path: &Path, baseline: Baseline) {
        self.pass.touched.insert(path.to_owned());
        if self.files.get(path) != Some(&baseline) {
            self.files.insert(path.to_owned(), baseline);
            self.is_changed = true;
        }
    }

    pub(crate) fn add_extra(&mut self, path: &Path, owner: &Path) {
        let owners = self.extras.entry(path.to_owned()).or_default();
        owners.insert(owner.to_owned());
    }

    pub(crate) fn failed(&mut self, repo: &Path, path: &Path, detail: &dyn Display) {
        tracing::warn!(path = %path.display(), error = %detail, "could not undo a change in a shared repository");
        self.reports.push(Report::Failed {
            folder: self.folder.to_owned(),
            repo: repo.to_owned(),
            path: path.to_owned(),
            detail: detail.to_string(),
            accounts: self.accounts.to_vec(),
        });
    }

    /// Keeps what was taken out as an item, joining a recent one for the same path.
    pub(crate) fn record(&mut self, taken: Taken) {
        let now = Timestamp::now();
        let joined = self
            .quarantine
            .recent(&taken.path, taken.kind, now)
            .and_then(|id| self.quarantine.get(id).cloned());
        let (manifest, is_new) = match joined {
            Some(mut manifest) => {
                for detail in taken.details {
                    if !manifest.details.contains(&detail) {
                        manifest.details.push(detail);
                    }
                }
                for saved in taken.saved {
                    manifest.saved.retain(|old| old.path != saved.path);
                    manifest.saved.push(saved);
                }
                manifest.repeats += 1;
                if let Err(error) = self.quarantine.update(manifest.clone(), &taken.files) {
                    tracing::warn!(%error, "could not keep what the guard took out");
                }
                (manifest, false)
            }
            None => {
                let id = match self.store.take_id() {
                    Ok(id) => id,
                    Err(error) => {
                        tracing::error!(%error, "could not number an item");
                        return;
                    }
                };
                let manifest = Manifest {
                    id,
                    time: now,
                    kind: taken.kind,
                    folder: self.folder.to_owned(),
                    repo: taken.repo,
                    path: taken.path,
                    details: taken.details,
                    accounts: self.accounts.to_vec(),
                    state: crate::quarantine::ItemState::Quarantined,
                    saved: taken.saved,
                    repeats: 0,
                };
                if let Err(error) = self.quarantine.add(manifest.clone(), &taken.files) {
                    tracing::warn!(%error, "could not keep what the guard took out");
                }
                (manifest, true)
            }
        };
        tracing::warn!(
            id = manifest.id,
            kind = ?manifest.kind,
            path = %manifest.path.display(),
            details = ?manifest.details,
            "took a change made while an account could write the folder out of a shared repository"
        );
        self.reports.push(Report::Taken {
            item: Item::from(&manifest),
            is_new,
        });
    }
}

/// Checks a `.git` entry (a folder, a `.git` file, or a link), the git folder it leads to,
/// and git folders nested in it (submodules, linked worktrees).
pub(crate) fn check_dotgit(env: &mut Env<'_>, path: &Path) {
    match links::check_dotgit(env, path) {
        Found::GitDir(gitdir) => {
            check_gitdir(env, &gitdir);
            for nested in crate::scan::nested_gitdirs(&gitdir) {
                check_gitdir(env, &nested);
            }
        }
        Found::Nothing => {}
    }
}

/// Checks a git folder: its configuration and what that pulls in, its hooks, and the file
/// that points a linked worktree at the common folder.
pub(crate) fn check_gitdir(env: &mut Env<'_>, gitdir: &Path) {
    if !paths::is_inside(gitdir, env.folder) || !env.pass.checked.insert(gitdir.to_owned()) {
        return;
    }
    let layout = repo::layout(gitdir);
    let context = Context {
        gitdir: Some(gitdir),
        folder: env.folder,
        home: env.home,
    };
    let mut approved: Vec<Approved> = Vec::new();
    let mut files = Vec::new();
    if layout.is_linked {
        if let Some(common) = links::check_commondir(env, gitdir, &layout.repo)
            && let Some(Baseline::Config {
                approved: common_approved,
                ..
            }) = env.baseline(&common.join("config"))
        {
            // The common configuration's hooks folder applies here, relative to this tree.
            approved.extend(common_approved.iter().cloned());
        }
    } else {
        files.push(gitdir.join("config"));
        hooks::check(env, &gitdir.join("hooks"), &layout.repo, gitdir);
    }
    files.push(gitdir.join("config.worktree"));
    let mut queue: VecDeque<(PathBuf, usize)> = files.into_iter().map(|file| (file, 0)).collect();
    while let Some((file, depth)) = queue.pop_front() {
        let found = config::check(env, &file, &layout.repo, &context);
        if depth < MAX_INCLUDE_DEPTH {
            for target in include_targets(&found, &file, env.home) {
                if paths::is_inside(&target, env.folder) {
                    env.add_extra(&target, gitdir);
                    queue.push_back((target, depth + 1));
                }
            }
        }
        approved.extend(found);
    }
    for value in hooks_paths(&approved) {
        let Some(dir) = expand_path(&value, &layout.hook_base, env.home) else {
            continue;
        };
        let dir = paths::normalize(&dir);
        if paths::is_inside(&dir, env.folder) {
            env.add_extra(&dir, gitdir);
            hooks::check(env, &dir, &layout.repo, gitdir);
        }
    }
}

/// Configuration and hooks that the user's global git configuration keeps inside this
/// folder: they apply to every repository, so they are guarded too.
pub(crate) fn check_global(env: &mut Env<'_>, global: &crate::global::GlobalPaths) {
    let context = Context {
        gitdir: None,
        folder: env.folder,
        home: env.home,
    };
    for (file, source) in &global.config_files {
        if paths::is_inside(file, env.folder) {
            env.add_extra(file, source);
            config::check(env, file, source, &context);
        }
    }
    for (dir, source) in &global.hooks_dirs {
        if paths::is_inside(dir, env.folder) {
            env.add_extra(dir, source);
            hooks::check(env, dir, source, source);
        }
    }
}

fn include_targets(approved: &[Approved], file: &Path, home: &Path) -> Vec<PathBuf> {
    let base = file.parent().unwrap_or(Path::new("/"));
    approved
        .iter()
        .filter(|entry| is_include(&entry.name.0))
        .filter_map(|entry| expand_path(&entry.value.as_ref()?.0, base, home))
        .map(|path| paths::normalize(&path))
        .collect()
}

fn is_include(name: &[u8]) -> bool {
    crate::config::parse::NameParts::split(name).is_some_and(|parts| {
        matches!(parts.section, b"include" | b"includeif") && parts.variable == b"path"
    })
}

fn hooks_paths(approved: &[Approved]) -> Vec<Vec<u8>> {
    approved
        .iter()
        .filter(|entry| entry.name.0 == b"core.hookspath")
        .filter_map(|entry| entry.value.as_ref().map(|value| value.0.clone()))
        .collect()
}
