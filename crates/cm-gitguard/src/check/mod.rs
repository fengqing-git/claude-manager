//! Comparing a repository's guarded files with their baselines. While no account can change
//! the folder (or for files unchanged since one could), what is there becomes the baseline;
//! otherwise anything new or changed that git would act on dangerously is taken out.

pub(crate) mod approve;
mod bases;
mod beyond;
mod config;
mod hooks;
mod links;
pub(crate) mod outside;
mod reach;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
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
use crate::watch::Inbox;

pub(crate) use self::bases::from_git_folder;
pub(crate) use self::beyond::{Beyond, Include};
pub(crate) use self::links::Found;
pub(crate) use self::outside::check_outside;
use self::outside::{Key, Route, Source};

/// How deep `include.path` may nest, as in git.
pub(crate) const MAX_INCLUDE_DEPTH: usize = 10;
/// The user's own links followed one after another in a shared folder, at most.
pub(crate) const MAX_LINKS: usize = 32;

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
    /// Told of new ones at once, so that no change to them goes unseen from their check on.
    pub(crate) inbox: &'a Inbox,
    /// Where every guarded folder sends git outside itself.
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
    /// Where the user's own links checked last lead out of the folder.
    pub(crate) led_out: Vec<PathBuf>,
    /// What the git folders checked name outside the folder, still to be followed.
    pub(crate) beyond: Vec<Beyond>,
    /// What sends git to other places than before, for the folders there to guard.
    pub(crate) redirected: Vec<Key>,
}

/// What one round of checks (a batch of events, or a walk) has seen.
#[derive(Debug, Default)]
pub(crate) struct Pass {
    /// Files and folders already checked, so each is checked once.
    pub(crate) checked: HashSet<PathBuf>,
    /// Paths whose baselines were set or still hold; the rest are gone after a whole walk.
    pub(crate) touched: HashSet<PathBuf>,
    /// Where the user's own links at the checked paths, or above them, led.
    pub(crate) led_to: HashMap<PathBuf, PathBuf>,
    /// The same for the other folders, where this one's repositories send git.
    pub(crate) elsewhere: BTreeMap<PathBuf, Pass>,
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

/// Whether `path` in `folder`, or a folder above it, changed since then.
pub(crate) fn is_changed_since(path: &Path, folder: &Path, since: Option<SystemTime>) -> bool {
    since.is_some_and(|since| {
        fsops::last_change(path, folder).map_or(true, |changed| changed >= since)
    })
}

impl Env<'_> {
    /// Whether what is at `path` counts as an account's change: one could change the folder,
    /// and the path (or a folder above it) changed since then.
    pub(crate) fn is_suspect(&self, path: &Path) -> bool {
        is_changed_since(path, self.folder, self.since)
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
        if let Some(owners) = self.extras.get_mut(path) {
            owners.insert(owner.clone());
            return;
        }
        self.inbox.add_extra(path);
        self.extras
            .insert(path.to_owned(), BTreeSet::from([owner.clone()]));
    }

    /// The user's own link at `path`, or above it, leads to `resolved`: returned when that is
    /// in the folder, where it is guarded for `owner` too, and else left in `led_out`.
    fn follow_link(&mut self, path: &Path, resolved: PathBuf, owner: &Owner) -> Option<PathBuf> {
        self.pass.led_to.insert(path.to_owned(), resolved.clone());
        if paths::is_inside(&resolved, self.folder) {
            self.add_extra(&resolved, owner);
            return Some(resolved);
        }
        self.led_out.push(resolved);
        None
    }

    /// Where `path`, checked already in this round, led, for another `owner`.
    fn followed(&mut self, path: &Path, owner: &Owner) -> Option<PathBuf> {
        let mut end = path.to_owned();
        for _ in 0..MAX_LINKS {
            let Some(next) = self.pass.led_to.get(&end).cloned() else {
                return Some(end);
            };
            end = self.follow_link(&end, next, owner)?;
        }
        None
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

    /// Whether `path` is not, or not only, for this folder to guard.
    fn is_elsewhere(&self, path: &Path) -> bool {
        !paths::is_inside(path, self.folder)
            || self
                .shared
                .iter()
                .any(|root| root != self.folder && paths::is_inside(path, root))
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
/// may run them from), and the file that points a linked worktree at the common folder. What
/// its configuration names outside the folder is left in `beyond`.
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
    let mut beyond = Beyond::new(gitdir, &layout.repo);
    env.led_out.clear();
    if layout.is_linked {
        if let Some(common) = links::check_commondir(env, gitdir, &layout.repo) {
            // The common configuration's hooks folder applies here, relative to this tree. Its
            // files are checked as the common folder's first; git goes no further than that one.
            if !repo::layout(&common).is_linked {
                check_gitdir(env, &common);
            }
            files.push(common.join("config"));
        }
        env.led_out.clear();
    } else {
        files.push(gitdir.join("config"));
        hooks::check(env, &gitdir.join("hooks"), &layout.repo, &owner);
        beyond.hooks_dirs.extend(env.led_out.drain(..));
    }
    files.push(gitdir.join("config.worktree"));
    // Each file as git names it (a relative include starts there, links or not), where it
    // is, and how deeply it is included.
    let mut queue: VecDeque<(PathBuf, PathBuf, usize)> = files
        .into_iter()
        .map(|file| (file.clone(), file, 0))
        .collect();
    let mut seen = HashSet::new();
    while let Some((named, file, depth)) = queue.pop_front() {
        if !seen.insert(named.clone()) {
            continue;
        }
        let found = config::check(env, &file, &layout.repo, &context, &owner);
        for file in env.led_out.drain(..) {
            beyond.includes.push(Include::led_to(&named, file, depth));
        }
        if depth < MAX_INCLUDE_DEPTH {
            for target in include_targets(&found, &named, env.home) {
                let leads_to = env.follow(&target, &mut beyond.routes);
                if env.is_elsewhere(&leads_to) {
                    beyond
                        .includes
                        .push(Include::named(target.clone(), depth + 1));
                }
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
            let dir = env.follow(&dir, &mut beyond.routes);
            if paths::is_inside(&dir, env.folder) {
                env.add_extra(&dir, &owner);
                hooks::check(env, &dir, &layout.repo, &owner);
                beyond.hooks_dirs.extend(env.led_out.drain(..));
            }
            if env.is_elsewhere(&dir) {
                beyond.hooks_dirs.insert(dir);
            }
        }
    }
    beyond.starts = starts;
    if beyond.is_empty() {
        outside::forget(env, Source::GitDir(gitdir.to_owned()));
    } else {
        env.beyond.push(beyond);
    }
}

/// The user's global configuration files, what they include, and the hooks folders they
/// name, where they are in this folder: they apply to every repository, so they are guarded
/// too.
pub(crate) fn check_global(env: &mut Env<'_>, global: &crate::global::GlobalPaths) {
    for (file, source) in &global.config_files {
        if paths::is_inside(file, env.folder) {
            check_config_for(env, file, source, &Owner::Global);
        }
    }
    for (dir, source) in &global.hooks_dirs {
        if paths::is_inside(dir, env.folder) {
            check_hooks_for(env, dir, source, &Owner::Global);
        }
    }
}

/// Checks a configuration file in this folder that is part of none of its git folders, for
/// `owner`; returns what it approves, as `config::check` does.
pub(crate) fn check_config_for(
    env: &mut Env<'_>,
    file: &Path,
    repo: &Path,
    owner: &Owner,
) -> Vec<Approved> {
    let context = Context {
        gitdir: None,
        folder: env.folder,
        home: env.home,
    };
    env.add_extra(file, owner);
    config::check(env, file, repo, &context, owner)
}

/// Checks a hooks folder in this folder that is named from somewhere else, for `owner`.
pub(crate) fn check_hooks_for(env: &mut Env<'_>, dir: &Path, repo: &Path, owner: &Owner) {
    env.add_extra(dir, owner);
    hooks::check(env, dir, repo, owner);
}

/// The files `approved`, the entries of `file` as git names it, include.
pub(crate) fn include_targets(approved: &[Approved], file: &Path, home: &Path) -> Vec<PathBuf> {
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

pub(crate) fn hooks_paths(approved: &[Approved]) -> Vec<Vec<u8>> {
    approved
        .iter()
        .filter(|entry| entry.name.0 == b"core.hookspath")
        .filter_map(|entry| entry.value.as_ref().map(|value| value.0.clone()))
        .collect()
}
