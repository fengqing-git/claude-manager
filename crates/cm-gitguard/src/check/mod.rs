//! Comparing a repository's guarded files with their baselines. While no account can change
//! the folder (or for files unchanged since one could), what is there becomes the baseline;
//! otherwise anything new or changed that git would act on dangerously is taken out.

pub(crate) mod approve;
mod bases;
mod config;
mod hooks;
mod links;
pub(crate) mod outside;
mod reach;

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
use self::outside::Route;
pub(crate) use self::outside::check_outside;

/// How deep `include.path` may nest, as in git.
const MAX_INCLUDE_DEPTH: usize = 10;

/// What a guarded path outside git folders belongs to: what is checked again when it
/// changes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Owner {
    /// A git folder, or a pointer leading out of its folder.
    Repo(PathBuf),
    /// The user's global configuration.
    Global,
}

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
    /// Guarded paths outside git folders, and what they belong to.
    pub(crate) extras: &'a mut BTreeMap<PathBuf, BTreeSet<Owner>>,
    /// Paths in each git folder's configuration that start outside shared folders, and where
    /// they led: leading elsewhere means checking the git folder again.
    pub(crate) routes: &'a mut BTreeMap<PathBuf, Vec<Route>>,
    /// What pointers leading out of every guarded folder send git back to.
    pub(crate) outside: &'a mut outside::Registry,
    /// Every place each git folder's hooks may run from, as seen while the folder is
    /// guarded (see the `bases` module).
    pub(crate) hook_bases: &'a mut BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Every guarded folder.
    pub(crate) shared: &'a [PathBuf],
    /// Relative `core.hooksPath` values in the user's global configuration, each with the
    /// file naming it: every repository's hooks may run from there.
    pub(crate) global_hooks: &'a [(Vec<u8>, PathBuf)],
    pub(crate) pass: &'a mut Pass,
    pub(crate) is_changed: bool,
}

/// What one round of checks (a batch of events, or a walk) has seen.
#[derive(Debug, Default)]
pub(crate) struct Pass {
    /// Files and folders already checked, so each is checked once.
    pub(crate) checked: HashSet<PathBuf>,
    /// Paths whose baselines were set or still hold; the rest are gone after a whole walk.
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

    /// What is at `path` still matches its baseline, which a whole walk then keeps.
    pub(crate) fn keep(&mut self, path: &Path) {
        self.pass.touched.insert(path.to_owned());
    }

    pub(crate) fn add_extra(&mut self, path: &Path, owner: &Owner) {
        let owners = self.extras.entry(path.to_owned()).or_default();
        owners.insert(owner.clone());
    }

    /// Where `path` leads once links outside shared folders are followed, as git follows
    /// them. Unless it starts in a shared folder, the way there is kept in `routes`.
    fn follow(&self, path: &Path, routes: &mut Vec<Route>) -> PathBuf {
        let route = Route::outside(path.to_owned(), self.shared);
        let leads_to = route.leads_to.clone();
        let is_shared = self.shared.iter().any(|root| paths::is_inside(path, root));
        if !is_shared && !routes.contains(&route) {
            routes.push(route);
        }
        leads_to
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

/// Checks a git folder: its configuration and what that pulls in, its hooks (wherever git
/// may run them from), and the file that points a linked worktree at the common folder.
pub(crate) fn check_gitdir(env: &mut Env<'_>, gitdir: &Path) {
    if !paths::is_inside(gitdir, env.folder) || !env.pass.checked.insert(gitdir.to_owned()) {
        return;
    }
    let layout = repo::layout(gitdir);
    let owner = Owner::Repo(gitdir.to_owned());
    let context = Context {
        gitdir: Some(gitdir),
        folder: env.folder,
        home: env.home,
    };
    let mut approved: Vec<Approved> = Vec::new();
    let mut files = Vec::new();
    // Every configuration file git reads for this folder.
    let mut read = Vec::new();
    let mut routes = Vec::new();
    if layout.is_linked {
        if let Some(common) = links::check_commondir(env, gitdir, &layout.repo) {
            let common_config = common.join("config");
            if let Some(Baseline::Config {
                approved: common_approved,
                ..
            }) = env.baseline(&common_config)
            {
                // The common configuration's hooks folder applies here, relative to this tree.
                approved.extend(common_approved.iter().cloned());
            }
            read.push(common_config);
        }
    } else {
        files.push(gitdir.join("config"));
        hooks::check(env, &gitdir.join("hooks"), &layout.repo, &owner);
    }
    files.push(gitdir.join("config.worktree"));
    // Each file as git names it (a relative include starts there, links or not), where it
    // is, and how deeply it is included.
    let mut queue: VecDeque<(PathBuf, PathBuf, usize)> = files
        .into_iter()
        .map(|file| (file.clone(), file, 0))
        .collect();
    while let Some((named, file, depth)) = queue.pop_front() {
        let found = config::check(env, &file, &layout.repo, &context, &owner);
        if depth < MAX_INCLUDE_DEPTH {
            for target in include_targets(&found, &named, env.home) {
                let leads_to = env.follow(&target, &mut routes);
                if paths::is_inside(&leads_to, env.folder) {
                    env.add_extra(&leads_to, &owner);
                    queue.push_back((target, leads_to, depth + 1));
                }
            }
        }
        approved.extend(found);
        read.push(file);
    }
    let starts = bases::of(env, gitdir, &layout, &read);
    let home = env.home;
    let values: Vec<Vec<u8>> = hooks_paths(&approved)
        .into_iter()
        .chain(env.global_hooks.iter().map(|(value, _)| value.clone()))
        .collect();
    for value in values {
        let dirs: Vec<PathBuf> = starts
            .iter()
            .filter_map(|base| expand_path(&value, base, home))
            .map(|dir| paths::normalize(&dir))
            .chain(bases::from_git_folder(gitdir, &value, home))
            .collect();
        for dir in dirs {
            let dir = env.follow(&dir, &mut routes);
            if paths::is_inside(&dir, env.folder) {
                env.add_extra(&dir, &owner);
                hooks::check(env, &dir, &layout.repo, &owner);
            }
        }
    }
    if routes.is_empty() {
        env.routes.remove(gitdir);
    } else {
        env.routes.insert(gitdir.to_owned(), routes);
    }
}

/// The user's global configuration files, what they include, and the hooks folders they
/// name, where they are in this folder: they apply to every repository, so they are guarded
/// too.
pub(crate) fn check_global(env: &mut Env<'_>, global: &crate::global::GlobalPaths) {
    let context = Context {
        gitdir: None,
        folder: env.folder,
        home: env.home,
    };
    for (file, source) in &global.config_files {
        if paths::is_inside(file, env.folder) {
            env.add_extra(file, &Owner::Global);
            config::check(env, file, source, &context, &Owner::Global);
        }
    }
    for (dir, source) in &global.hooks_dirs {
        if paths::is_inside(dir, env.folder) {
            env.add_extra(dir, &Owner::Global);
            hooks::check(env, dir, source, &Owner::Global);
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
