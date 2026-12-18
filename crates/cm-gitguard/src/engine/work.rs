//! Turning watched changes and walks into checks.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Core, ScanRequest, Shared, folders};
use crate::baseline::Baseline;
use crate::bytes::Bytes;
use crate::check::{self, Env, Owner, Pass};
use crate::global::GlobalPaths;
use crate::item::Report;
use crate::paths::{below, file_name_is, same_name};
use crate::scan::{self, Found, Outcome};
use crate::{global, paths, repo};

/// How far above a changed file a bare git folder is looked for.
const MAX_LOOK_UP: usize = 8;

/// What a changed path asks to have checked.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    DotGit(PathBuf),
    GitDir(PathBuf),
    /// The user's global configuration, or something it or configuration read through a
    /// pointer leading out of a folder points at.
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
    let targets: BTreeSet<Target> = {
        let core = shared.core();
        let Some(state) = core.folders.get(folder) else {
            return Vec::new();
        };
        changed
            .iter()
            .flat_map(|path| targets(folder, &state.extras, path))
            .collect()
    };
    // What the global configuration names may have changed with it.
    let mut reports = if targets.contains(&Target::Global) {
        refresh_global(shared, Some(folder), None)
    } else {
        Vec::new()
    };
    let mut core = shared.core();
    if !core.folders.contains_key(folder) {
        return reports;
    }
    let mut pass = Pass::default();
    for target in targets {
        run(&mut core, folder, &mut pass, &mut reports, &target);
    }
    publish_extras(&core, folder);
    reports
}

/// Reads the global configuration again. When it sends git anywhere new, every folder but
/// `checking` (which is about to) guards its part at once. When repositories' hooks may run
/// from more folders, every folder but `walking` (about to be walked whole) is walked again;
/// when the values remembered for the epoch grew, it also checks the git folders it knows at
/// once.
fn refresh_global(shared: &Shared, checking: Option<&Path>, walking: Option<&Path>) -> Vec<Report> {
    let (home, files, folders) = {
        let core = shared.core();
        let folders: Vec<PathBuf> = core.folders.keys().cloned().collect();
        (core.home.clone(), core.global_files.clone(), folders)
    };
    let mut found = global::read(&home, &files, &folders);
    let mut core = shared.core();
    found.keep_from(&core.global);
    let is_moved = found.leads_elsewhere_than(&core.global);
    let before = hook_values(&core);
    let is_epoch = core
        .folders
        .values()
        .any(|folder| folder.record.epoch.is_some());
    let own = if is_epoch {
        own_hooks(&core, &found)
    } else {
        Vec::new()
    };
    let state = &mut *core;
    let is_remembered_more =
        is_epoch && state.remembered_hooks.remember(&own, &state.global, &found);
    if !is_epoch {
        state.remembered_hooks.forget();
    }
    state.global = found;
    let is_rebased = !hook_values(state).is_subset(&before);
    if is_rebased {
        for folder in core.folders.keys() {
            if Some(folder.as_path()) != walking {
                shared.queue_scan(ScanRequest {
                    folder: folder.clone(),
                    start: folder.clone(),
                    is_closing: false,
                    is_from_events: true,
                });
            }
        }
    }
    let mut reports = Vec::new();
    // Values past what is remembered wait for the walks, which pause between them.
    if is_rebased && is_remembered_more {
        check_known_repos(&mut core, walking, &mut reports);
    }
    if !is_moved {
        return reports;
    }
    let others: Vec<PathBuf> = core
        .folders
        .keys()
        .filter(|other| Some(other.as_path()) != checking)
        .cloned()
        .collect();
    for other in others {
        let mut pass = Pass::default();
        run(&mut core, &other, &mut pass, &mut reports, &Target::Global);
        publish_extras(&core, &other);
    }
    reports
}

/// Checks again, in every folder but `walking`, each git folder the guard knows there and
/// each pointer leading out of it, whose hooks may run from more folders now.
fn check_known_repos(core: &mut Core, walking: Option<&Path>, reports: &mut Vec<Report>) {
    let due: Vec<(PathBuf, Vec<Target>)> = core
        .folders
        .iter()
        .filter(|(folder, _)| Some(folder.as_path()) != walking)
        .map(|(folder, state)| {
            let gitdirs = state.hook_bases.keys().map(|gitdir| {
                if file_name_is(gitdir, ".git") {
                    Target::DotGit(gitdir.clone())
                } else {
                    Target::GitDir(gitdir.clone())
                }
            });
            let pointers = core
                .outside
                .keys()
                .filter(|(owner, _)| owner == folder)
                .map(|(_, pointer)| Target::DotGit(pointer.clone()));
            (folder.clone(), gitdirs.chain(pointers).collect())
        })
        .collect();
    for (folder, targets) in due {
        let mut pass = Pass::default();
        for target in &targets {
            run(core, &folder, &mut pass, reports, target);
        }
        publish_extras(core, &folder);
    }
}

/// The user's own relative `core.hooksPath` values: those read from files outside shared
/// folders, which no account can change, and those the baselines of global configuration
/// files in shared folders approve, which the records keep across restarts.
fn own_hooks(core: &Core, found: &GlobalPaths) -> Vec<(Vec<u8>, PathBuf)> {
    let is_shared = |file: &Path| {
        core.folders
            .keys()
            .any(|folder| paths::is_inside(file, folder))
    };
    let mut own: Vec<(Vec<u8>, PathBuf)> = found
        .relative_hooks
        .iter()
        .filter(|(_, file)| !is_shared(file))
        .cloned()
        .collect();
    for (file, _) in found.config_files.iter().chain(&core.global.config_files) {
        let baseline = core
            .folders
            .iter()
            .filter(|(folder, _)| paths::is_inside(file, folder))
            .find_map(|(_, state)| state.record.files.get(file));
        let Some(Baseline::Config { approved, .. }) = baseline else {
            continue;
        };
        for entry in approved {
            if let Some(Bytes(value)) = &entry.value
                && entry.name.0 == b"core.hookspath"
                && global::is_relative(value)
            {
                own.push((value.clone(), file.clone()));
            }
        }
    }
    own
}

/// The relative `core.hooksPath` values every repository's hooks folders are taken from.
fn hook_values(core: &Core) -> BTreeSet<Vec<u8>> {
    core.remembered_hooks
        .in_use(&core.global)
        .into_iter()
        .map(|(value, _)| value)
        .collect()
}

/// Which checks a changed path calls for.
fn targets(root: &Path, extras: &BTreeMap<PathBuf, BTreeSet<Owner>>, path: &Path) -> Vec<Target> {
    let mut found = Vec::new();
    // The path or the folder it is in, and paths below it: a link in place of a folder above
    // one sends git elsewhere.
    let here = [Some(path), path.parent()]
        .into_iter()
        .flatten()
        .filter_map(|candidate| extras.get(candidate));
    let under = extras
        .range::<Path, _>((Bound::Excluded(path), Bound::Unbounded))
        .take_while(|(extra, _)| extra.starts_with(path))
        .map(|(_, owners)| owners);
    for owner in here.chain(under).flatten() {
        found.push(match owner {
            Owner::Global => Target::Global,
            Owner::Repo(owner) if below(owner, root).is_none() => Target::Global,
            // A `.git` folder, or a pointer whose configuration lies outside.
            Owner::Repo(owner) if file_name_is(owner, ".git") => Target::DotGit(owner.clone()),
            Owner::Repo(owner) => Target::GitDir(owner.clone()),
        });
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
    let before = sent_back(core, folder);
    with_env(core, folder, pass, reports, |env, global| match target {
        Target::DotGit(path) => check::check_dotgit(env, path),
        Target::GitDir(path) => check::check_gitdir(env, path),
        Target::Global => {
            check::check_global(env, global);
            check::check_outside(env);
        }
    });
    let after = sent_back(core, folder);
    if before != after {
        guard_elsewhere(core, folder, &before, &after, reports);
    }
}

/// Where pointers in `folder` leading out of it send git back to.
fn sent_back(core: &Core, folder: &Path) -> BTreeSet<PathBuf> {
    core.outside
        .iter()
        .filter(|((owner, _), _)| owner == folder)
        .flat_map(|(_, outside)| outside.hooks_dirs.iter().chain(&outside.config_files))
        .cloned()
        .collect()
}

/// Other folders holding what pointers in `folder` send git to guard it with their own
/// epoch and baselines.
fn guard_elsewhere(
    core: &mut Core,
    folder: &Path,
    before: &BTreeSet<PathBuf>,
    after: &BTreeSet<PathBuf>,
    reports: &mut Vec<Report>,
) {
    let others: Vec<PathBuf> = core
        .folders
        .keys()
        .filter(|other| other.as_path() != folder)
        .filter(|other| {
            before
                .union(after)
                .any(|path| paths::is_inside(path, other))
        })
        .cloned()
        .collect();
    for other in others {
        let mut pass = Pass::default();
        with_env(core, &other, &mut pass, reports, |env, _| {
            check::check_outside(env);
        });
        publish_extras(core, &other);
    }
}

/// Reads again the configuration behind pointers leading out of folders, and the global
/// configuration, when one of its files, or where a path to them leads, changed; checks a
/// git folder again when a path its configuration names leads elsewhere. Only while an
/// account can change some folder: when one starts, the walk reads them anyway.
pub(super) fn poll_outside(shared: &Shared) {
    let (due, is_global_stale) = {
        let mut core = shared.core();
        if core
            .folders
            .values()
            .all(|folder| folder.record.epoch.is_none())
        {
            return;
        }
        let folders: Vec<PathBuf> = core.folders.keys().cloned().collect();
        let mut due: Vec<(PathBuf, PathBuf)> = core
            .outside
            .iter()
            .filter(|(_, outside)| outside.is_stale(&folders))
            .map(|(key, _)| key.clone())
            .collect();
        for (path, folder) in &mut core.folders {
            let moved: Vec<PathBuf> = folder
                .routes
                .iter()
                .filter(|(_, routes)| routes.iter().any(|route| !route.is_current(&folders)))
                .map(|(gitdir, _)| gitdir.clone())
                .collect();
            for gitdir in moved {
                // Checking the git folder records them again, if it is still one.
                folder.routes.remove(&gitdir);
                due.push((path.clone(), gitdir));
            }
        }
        (due, core.global.is_stale(&folders))
    };
    if is_global_stale {
        let reports = refresh_global(shared, None, None);
        shared.send(reports);
    }
    for (folder, path) in due {
        let reports = check_paths(shared, &folder, &BTreeSet::from([path]));
        shared.send(reports);
    }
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
        remembered_hooks,
        outside,
        ..
    } = core;
    let shared: Vec<PathBuf> = folders.keys().cloned().collect();
    let global_hooks = remembered_hooks.in_use(global);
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
        routes: &mut state.routes,
        outside,
        hook_bases: &mut state.hook_bases,
        shared: &shared,
        global_hooks: &global_hooks,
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
        let reports = refresh_global(shared, Some(&request.folder), Some(&request.folder));
        shared.send(reports);
    }
    let mut pass = Pass::default();
    let mut reports = Vec::new();
    if !is_full {
        // The subtree may itself sit inside a repository, or hold what the global
        // configuration names.
        let found = {
            let core = shared.core();
            let extras = core
                .folders
                .get(&request.folder)
                .map(|state| state.extras.clone())
                .unwrap_or_default();
            targets(&request.folder, &extras, &request.start)
        };
        if found.contains(&Target::Global) {
            reports = refresh_global(shared, Some(&request.folder), None);
        }
        let mut core = shared.core();
        for target in found {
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

/// After a whole walk, pointers leading out of the folder that are gone are forgotten. While
/// no account can change the folder, baselines of files that are gone are dropped too, and
/// copies nothing refers to any more.
fn forget_unseen(core: &mut Core, folder: &Path, pass: &Pass) {
    core.outside
        .retain(|(owner, pointer), _| owner != folder || pass.touched.contains(pointer));
    if let Some(state) = core.folders.get_mut(folder) {
        state
            .routes
            .retain(|gitdir, _| pass.checked.contains(gitdir));
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_above_a_guarded_path_checks_what_names_it() {
        let root = Path::new("/r");
        let extras = BTreeMap::from([
            (
                PathBuf::from("/r/app/tools/hooks"),
                BTreeSet::from([Owner::Repo(PathBuf::from("/r/app/.git"))]),
            ),
            (
                PathBuf::from("/r/lib/conf/extra.inc"),
                BTreeSet::from([Owner::Repo(PathBuf::from("/r/lib/repo.git"))]),
            ),
        ]);
        let checks = |path: &str| targets(root, &extras, Path::new(path));

        assert_eq!(
            checks("/r/app/tools"),
            [Target::DotGit(PathBuf::from("/r/app/.git"))]
        );
        assert_eq!(
            checks("/r/lib"),
            [Target::GitDir(PathBuf::from("/r/lib/repo.git"))]
        );
        assert_eq!(
            checks("/r/app/tools/hooks/pre-commit"),
            [Target::DotGit(PathBuf::from("/r/app/.git"))]
        );
        assert!(checks("/r/app/tools2").is_empty());
        assert!(checks("/r/other").is_empty());
    }

    #[test]
    fn paths_the_global_configuration_names_are_checked_with_it_wherever_they_are() {
        let root = Path::new("/r");
        let extras = BTreeMap::from([
            (
                PathBuf::from("/r/dotfiles/gitconfig"),
                BTreeSet::from([Owner::Global]),
            ),
            (
                PathBuf::from("/r/team/extra.inc"),
                BTreeSet::from([Owner::Repo(PathBuf::from("/elsewhere/app/.git"))]),
            ),
        ]);
        let checks = |path: &str| targets(root, &extras, Path::new(path));

        assert_eq!(checks("/r/dotfiles/gitconfig"), [Target::Global]);
        assert_eq!(checks("/r/dotfiles"), [Target::Global]);
        assert_eq!(checks("/r/team/extra.inc"), [Target::Global]);
    }
}
