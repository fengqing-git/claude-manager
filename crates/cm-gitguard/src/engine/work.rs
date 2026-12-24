//! Turning watched changes and walks into checks.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::poll::Subject;
use super::{Core, ScanRequest, Shared, across, folders, own};
use crate::check::outside::{Key, Looked, Source};
use crate::check::{self, Env, Owner, Pass};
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
    /// The user's global configuration, or something it, or configuration that sends git here
    /// from another folder, points at.
    Global,
}

impl Target {
    /// The git folder at `path`, or whatever is there now when it is named `.git`.
    fn at(path: &Path) -> Self {
        if file_name_is(path, ".git") {
            Self::DotGit(path.to_owned())
        } else {
            Self::GitDir(path.to_owned())
        }
    }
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
    reports
}

/// Reads the global configuration again. When it sends git anywhere new, every folder but
/// `checking` (which is about to) guards its part at once. When repositories' hooks may run
/// from more folders, every folder but `walking` (about to be walked whole) is walked again;
/// when the values remembered for the epoch grew, it also checks the git folders it knows at
/// once. While the files do not answer, what was read before stays in use.
pub(super) fn refresh_global(
    shared: &Shared,
    checking: Option<&Path>,
    walking: Option<&Path>,
) -> Vec<Report> {
    let (home, files, folders) = {
        let core = shared.core();
        let folders: Vec<PathBuf> = core.folders.keys().cloned().collect();
        (core.home.clone(), core.global_files.clone(), folders)
    };
    let read = move || global::read(&home, &files, &folders);
    let found = shared.aside.one(Subject::Global, read);
    let mut core = shared.core();
    let Some(mut found) = found else {
        core.global.is_due = true;
        return Vec::new();
    };
    found.keep_from(&core.global);
    let is_moved = found.leads_elsewhere_than(&core.global);
    let before = hook_values(&core);
    let is_epoch = core
        .folders
        .values()
        .any(|folder| folder.record.epoch.is_some());
    let own = if is_epoch {
        own::hooks(&core, &found)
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
            let gitdirs = state.hook_bases.keys().map(|gitdir| Target::at(gitdir));
            let pointers = core
                .outside
                .keys()
                .filter(|(owner, _)| owner == folder)
                .filter_map(|(_, source)| match source {
                    Source::Pointer(pointer) => Some(Target::DotGit(pointer.clone())),
                    Source::GitDir(_) => None,
                });
            (folder.clone(), gitdirs.chain(pointers).collect())
        })
        .collect();
    for (folder, targets) in due {
        let mut pass = Pass::default();
        for target in &targets {
            run(core, &folder, &mut pass, reports, target);
        }
    }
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
    let found = with_env(core, folder, pass, reports, |env, global| {
        match target {
            Target::DotGit(path) => check::check_dotgit(env, path),
            Target::GitDir(path) => check::check_gitdir(env, path),
            Target::Global => {
                check::check_global(env, global);
                check::check_outside(env);
            }
        }
        (
            std::mem::take(&mut env.beyond),
            std::mem::take(&mut env.redirected),
        )
    });
    let Some((beyond, redirected)) = found else {
        return;
    };
    for beyond in beyond {
        across::follow(core, folder, beyond, pass, reports);
    }
    for key in redirected {
        across::guard(core, folder, &key, pass, reports);
    }
}

/// Checks again what sends git out of a folder, unless it was read again since `looked`.
pub(super) fn check_source(shared: &Shared, key: &Key, looked: &Arc<Looked>) -> Vec<Report> {
    let mut reports = Vec::new();
    let mut core = shared.core();
    let is_current = core
        .outside
        .get(key)
        .is_some_and(|outside| Arc::ptr_eq(&outside.looked, looked));
    if !is_current {
        return reports;
    }
    let (folder, source) = key;
    if let Source::GitDir(gitdir) = source
        && !repo::is_gitdir(gitdir)
    {
        // Whatever makes it one again is noticed like any other change.
        core.outside.remove(key);
        return reports;
    }
    let target = Target::at(source.path());
    run(
        &mut core,
        folder,
        &mut Pass::default(),
        &mut reports,
        &target,
    );
    reports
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
        inbox: &state.inbox,
        outside,
        hook_bases: &mut state.hook_bases,
        shared: &shared,
        global_hooks: &global_hooks,
        pass,
        is_changed: false,
        led_out: Vec::new(),
        beyond: Vec::new(),
        redirected: Vec::new(),
    };
    let result = run(&mut env, global);
    if env.is_changed {
        state.is_dirty = true;
    }
    Some(result)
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
    if is_full {
        // The walk may take long; what other configuration names here does not wait for it.
        let mut core = shared.core();
        let target = Target::Global;
        run(&mut core, &request.folder, &mut pass, &mut reports, &target);
        drop(core);
        shared.send(std::mem::take(&mut reports));
    } else {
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
    if is_full && outcome != Outcome::Stopped {
        let mut core = shared.core();
        let target = Target::Global;
        run(&mut core, &request.folder, &mut pass, &mut reports, &target);
        if let Some(state) = core.folders.get_mut(&request.folder) {
            state.is_walked = true;
            state.is_closed |= request.is_closing;
        }
        if outcome == Outcome::Complete {
            forget_unseen(&mut core, &request.folder, &pass);
        }
        finish_closings(&mut core, &request.folder, &mut reports);
    }
    shared.send(reports);
}

/// Ends the epochs whose closing check is done, once every folder was walked: until then a
/// repository in another one may send git somewhere that was not checked. `walked` just was.
fn finish_closings(core: &mut Core, walked: &Path, reports: &mut Vec<Report>) {
    if core.folders.values().any(|folder| !folder.is_walked) {
        return;
    }
    let closed: Vec<PathBuf> = core
        .folders
        .iter()
        .filter(|(_, folder)| folder.is_closed)
        .map(|(path, _)| path.clone())
        .collect();
    for folder in closed {
        if folder != walked {
            let mut pass = Pass::default();
            run(core, &folder, &mut pass, reports, &Target::Global);
        }
        folders::finish_closing(core, &folder);
    }
}

/// After a whole walk, what sent git out of the folder and is gone is forgotten. While no
/// account can change the folder, baselines of files that are gone are dropped too (once every
/// folder was walked: some may be for another one's repositories), and copies nothing refers to
/// any more.
fn forget_unseen(core: &mut Core, folder: &Path, pass: &Pass) {
    core.outside.retain(|(owner, source), _| {
        owner != folder
            || match source {
                Source::Pointer(pointer) => pass.touched.contains(pointer),
                Source::GitDir(gitdir) => pass.checked.contains(gitdir),
            }
    });
    let is_all_walked = core.folders.values().all(|folder| folder.is_walked);
    if let Some(state) = core.folders.get_mut(folder)
        && state.record.epoch.is_none()
        && is_all_walked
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
