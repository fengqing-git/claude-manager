//! Turning watched changes and walks into checks.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Core, ScanRequest, Shared, folders};
use crate::check::{self, Env, Pass};
use crate::item::Report;
use crate::paths::{below, same_name};
use crate::repo;
use crate::scan::{self, Found, Outcome};
use crate::{global, paths};

/// How far above a changed file a bare git folder is looked for.
const MAX_LOOK_UP: usize = 8;

/// What a changed path asks to have checked.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    DotGit(PathBuf),
    GitDir(PathBuf),
    /// Something the user's global configuration points at.
    Global,
}

pub(super) fn handle_events(shared: &Shared) {
    let batches: Vec<(PathBuf, crate::watch::Pending)> = {
        let core = shared.core();
        core.folders
            .iter()
            .map(|(path, folder)| (path.clone(), folder.inbox.take()))
            .filter(|(_, pending)| !pending.is_empty())
            .collect()
    };
    for (folder, pending) in batches {
        if pending.rescan {
            // A whole walk covers the paths as well.
            shared.queue_scan(ScanRequest {
                folder: folder.clone(),
                start: folder,
                is_closing: false,
                is_from_events: true,
            });
            continue;
        }
        for start in pending.subtrees {
            shared.queue_scan(ScanRequest {
                folder: folder.clone(),
                start,
                is_closing: false,
                is_from_events: true,
            });
        }
        if !pending.paths.is_empty() {
            let reports = check_paths(shared, &folder, &pending.paths);
            shared.send(reports);
        }
    }
}

fn check_paths(shared: &Shared, folder: &Path, changed: &BTreeSet<PathBuf>) -> Vec<Report> {
    let mut core = shared.core();
    let Some(state) = core.folders.get(folder) else {
        return Vec::new();
    };
    let targets: BTreeSet<Target> = changed
        .iter()
        .flat_map(|path| targets(folder, &state.extras, path))
        .collect();
    let mut pass = Pass::default();
    let mut reports = Vec::new();
    for target in targets {
        run(&mut core, folder, &mut pass, &mut reports, &target);
    }
    publish_extras(&core, folder);
    reports
}

/// Which checks a changed path calls for.
fn targets(root: &Path, extras: &BTreeMap<PathBuf, BTreeSet<PathBuf>>, path: &Path) -> Vec<Target> {
    let mut found = Vec::new();
    for candidate in [Some(path), path.parent()].into_iter().flatten() {
        for owner in extras.get(candidate).into_iter().flatten() {
            found.push(if below(owner, root).is_some() {
                Target::GitDir(owner.clone())
            } else {
                Target::Global
            });
        }
    }
    let Some(parts) = below(path, root) else {
        return found;
    };
    if let Some(index) = parts
        .iter()
        .position(|part| same_name(part, OsStr::new(".git")))
    {
        let mut dotgit = root.to_owned();
        dotgit.extend(&parts[..index]);
        dotgit.push(".git");
        let is_nested = parts.get(index + 1).is_some_and(|first| {
            same_name(first, OsStr::new("modules")) || same_name(first, OsStr::new("worktrees"))
        });
        if is_nested {
            let mut current = Some(path);
            while let Some(dir) = current.filter(|dir| *dir != dotgit && dir.starts_with(&dotgit)) {
                if repo::is_gitdir(dir) {
                    found.push(Target::GitDir(dir.to_owned()));
                    break;
                }
                current = dir.parent();
            }
        } else {
            found.push(Target::DotGit(dotgit));
        }
        return found;
    }
    let mut current = Some(path);
    for _ in 0..MAX_LOOK_UP {
        let Some(dir) = current.filter(|dir| dir.starts_with(root)) else {
            break;
        };
        if repo::is_gitdir(dir) {
            found.push(Target::GitDir(dir.to_owned()));
            break;
        }
        current = dir.parent();
    }
    found
}

/// Runs one check against the folder's state, with an environment built from `core`.
fn run(
    core: &mut Core,
    folder: &Path,
    pass: &mut Pass,
    reports: &mut Vec<Report>,
    target: &Target,
) {
    with_env(core, folder, pass, reports, |env, global| match target {
        Target::DotGit(path) => check::check_dotgit(env, path),
        Target::GitDir(path) => check::check_gitdir(env, path),
        Target::Global => check::check_global(env, global),
    });
}

pub(crate) fn with_env<R>(
    core: &mut Core,
    folder: &Path,
    pass: &mut Pass,
    reports: &mut Vec<Report>,
    run: impl FnOnce(&mut Env<'_>, &global::GlobalPaths) -> R,
) -> Option<R> {
    let Core {
        store,
        blobs,
        quarantine,
        home,
        folders,
        global,
        ..
    } = core;
    let state = folders.get_mut(folder)?;
    let (since, accounts) = match &state.record.epoch {
        Some(epoch) => (Some(SystemTime::from(epoch.since)), epoch.accounts.clone()),
        None => (None, state.writers.clone()),
    };
    let mut env = Env {
        folder,
        home,
        since,
        accounts: &accounts,
        files: &mut state.record.files,
        blobs,
        quarantine,
        store,
        reports,
        extras: &mut state.extras,
        pass,
        is_changed: false,
    };
    let result = run(&mut env, global);
    if env.is_changed {
        state.is_dirty = true;
    }
    Some(result)
}

fn publish_extras(core: &Core, folder: &Path) {
    if let Some(state) = core.folders.get(folder) {
        state
            .inbox
            .set_extras(state.extras.keys().cloned().collect());
    }
}

/// Walks a folder (or part of it) and checks every repository found.
pub(super) fn scan(shared: &Shared, request: &ScanRequest) {
    let is_full = request.start == request.folder;
    if is_full {
        let (home, files) = {
            let core = shared.core();
            (core.home.clone(), core.global_files.clone())
        };
        let found = global::read(&home, &files);
        shared.core().global = found;
    }
    let mut pass = Pass::default();
    let mut reports = Vec::new();
    if !is_full {
        // The subtree may itself sit inside a repository.
        let mut core = shared.core();
        let extras = core
            .folders
            .get(&request.folder)
            .map(|state| state.extras.clone())
            .unwrap_or_default();
        for target in targets(&request.folder, &extras, &request.start) {
            run(&mut core, &request.folder, &mut pass, &mut reports, &target);
        }
    }
    let outcome = scan::walk(&request.start, &shared.stop, &mut |found| {
        let target = match found {
            Found::DotGit(path) => Target::DotGit(path),
            Found::GitDir(path) => Target::GitDir(path),
        };
        let mut core = shared.core();
        run(&mut core, &request.folder, &mut pass, &mut reports, &target);
        drop(core);
        shared.send(std::mem::take(&mut reports));
    });
    let mut core = shared.core();
    if is_full {
        run(
            &mut core,
            &request.folder,
            &mut pass,
            &mut reports,
            &Target::Global,
        );
        if outcome == Outcome::Complete {
            forget_unseen(&mut core, &request.folder, &pass);
        }
    }
    publish_extras(&core, &request.folder);
    if request.is_closing && outcome != Outcome::Stopped {
        folders::finish_closing(&mut core, &request.folder);
    }
    drop(core);
    shared.send(reports);
}

/// After a whole walk while no account can change the folder, baselines of files that are
/// gone are dropped, and copies nothing refers to any more.
fn forget_unseen(core: &mut Core, folder: &Path, pass: &Pass) {
    if let Some(state) = core.folders.get_mut(folder)
        && state.record.epoch.is_none()
    {
        let before = state.record.files.len();
        state
            .record
            .files
            .retain(|path, _| pass.touched.contains(path) && paths::is_inside(path, folder));
        if state.record.files.len() != before {
            state.is_dirty = true;
        }
    }
    let referenced: BTreeSet<String> = core
        .folders
        .values()
        .flat_map(|state| state.record.files.values())
        .flat_map(|baseline| baseline.copies())
        .map(str::to_owned)
        .collect();
    core.blobs.retain(&referenced);
}
