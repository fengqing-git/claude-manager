//! Configuration git reads through a `.git` file or link leading out of the shared folder:
//! the git folder's `config` (the common folder's, for a linked worktree), its
//! `config.worktree`, and what they include. The guard only reads these files, never
//! changes them. Links on the way outside shared folders are followed as git follows them;
//! links in shared folders are not. What matters is where they send git back into shared
//! folders: hooks folders (a relative `core.hooksPath` starts at the working tree's top,
//! where the pointer is) and configuration files. Those are guarded like the folder's own;
//! what cannot be read as git reads it counts against keeping the pointer.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::config::MAX_CONFIG;
use super::{
    Env, MAX_INCLUDE_DEPTH, Owner, bases, check_config_for, check_hooks_for, is_include, links,
    reach,
};
use crate::config::parse::{Entry, parse};
use crate::config::value::expand_path;
use crate::fsops::{self, Contents, Meta};
use crate::paths;
use crate::repo::{self, MAX_POINTER};

/// Files read behind one pointer or git folder at most; git has no such limit, so more counts
/// as unreadable.
pub(crate) const MAX_FILES: usize = 64;

/// What was at a path: what is there, if anything, or why it could not be looked at.
pub(crate) type Stamp = Result<Option<Meta>, io::ErrorKind>;

pub(crate) fn stamp(path: &Path) -> Stamp {
    fsops::inspect(path).map_err(|error| error.kind())
}

/// A path as git is given it, and where it led once links were followed, as git follows
/// them. A link on the way may change while every file read stays the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) named: PathBuf,
    pub(crate) leads_to: PathBuf,
    /// Whether links in shared folders were followed too, as for a `.git` file or
    /// `commondir`; elsewhere only links outside them are.
    everywhere: bool,
}

impl Route {
    pub(crate) fn followed(named: PathBuf) -> Self {
        let leads_to = repo::resolve(&named);
        Self {
            named,
            leads_to,
            everywhere: true,
        }
    }

    /// `named` with the links on it outside shared folders followed.
    pub(crate) fn outside(named: PathBuf, shared: &[PathBuf]) -> Self {
        let leads_to = reach::outside_links(&named, shared);
        Self {
            named,
            leads_to,
            everywhere: false,
        }
    }

    pub(crate) fn is_current(&self, shared: &[PathBuf]) -> bool {
        let now = if self.everywhere {
            repo::resolve(&self.named)
        } else {
            reach::outside_links(&self.named, shared)
        };
        now == self.leads_to
    }
}

/// What was looked at to find out where git goes: a change to any of it means looking again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Looked {
    /// Every file read or looked for, as it was then.
    pub(crate) files: Vec<(PathBuf, Stamp)>,
    /// The paths that led to them.
    pub(crate) routes: Vec<Route>,
}

impl Looked {
    /// Whether git may be sent elsewhere now; `shared` are the guarded folders.
    pub(crate) fn is_stale(&self, shared: &[PathBuf]) -> bool {
        self.files.iter().any(|(path, seen)| stamp(path) != *seen)
            || self.routes.iter().any(|route| !route.is_current(shared))
    }

    /// Notes `route` and returns where it led.
    pub(crate) fn went(&mut self, route: Route) -> PathBuf {
        let leads_to = route.leads_to.clone();
        if !self.routes.contains(&route) {
            self.routes.push(route);
        }
        leads_to
    }
}

/// What in a guarded folder sends git out of it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    /// A `.git` file or link leading to a git folder elsewhere.
    Pointer(PathBuf),
    /// A git folder whose own configuration names files or hooks folders elsewhere.
    GitDir(PathBuf),
}

impl Source {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Pointer(path) | Self::GitDir(path) => path,
        }
    }
}

/// Where something in a folder sends git, among it back into shared folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Outside {
    /// The working tree, for items and notices.
    pub(crate) repo: PathBuf,
    pub(crate) hooks_dirs: BTreeSet<PathBuf>,
    pub(crate) config_files: BTreeSet<PathBuf>,
    pub(crate) looked: Arc<Looked>,
}

impl Outside {
    /// Whether any of it is in `folder`.
    pub(crate) fn reaches(&self, folder: &Path) -> bool {
        self.hooks_dirs
            .iter()
            .chain(&self.config_files)
            .any(|path| paths::is_inside(path, folder))
    }

    /// When not everything could be read, what was found before may still hold.
    pub(crate) fn keep_from(&mut self, before: &Self) {
        self.hooks_dirs.extend(before.hooks_dirs.iter().cloned());
        self.config_files
            .extend(before.config_files.iter().cloned());
    }

    fn leads_elsewhere_than(&self, before: &Self) -> bool {
        self.hooks_dirs != before.hooks_dirs || self.config_files != before.config_files
    }
}

/// The guarded folder, and what in it sends git elsewhere.
pub(crate) type Key = (PathBuf, Source);

/// Everything in guarded folders that sends git out of them.
pub(crate) type Registry = BTreeMap<Key, Outside>;

/// One reading of configuration outside a folder.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) hooks_dirs: BTreeSet<PathBuf>,
    pub(crate) config_files: BTreeSet<PathBuf>,
    pub(crate) looked: Looked,
    /// The first file git would read that the guard could not, and why.
    pub(crate) problem: Option<(PathBuf, String)>,
}

impl Reading {
    fn saw(&mut self, path: &Path, meta: Option<Meta>) {
        self.looked.files.push((path.to_owned(), Ok(meta)));
    }

    pub(crate) fn saw_now(&mut self, path: &Path) {
        self.looked.files.push((path.to_owned(), stamp(path)));
    }

    /// Where `named` leads once links outside shared folders are followed.
    pub(crate) fn follow(&mut self, named: PathBuf, shared: &[PathBuf]) -> PathBuf {
        self.looked.went(Route::outside(named, shared))
    }

    pub(crate) fn fail(&mut self, path: &Path, reason: impl Into<String>) {
        if self.problem.is_none() {
            self.problem = Some((path.to_owned(), reason.into()));
        }
    }
}

/// Reads the configuration git uses through `pointer`, which leads to a git folder along
/// `route`; `shared` are the guarded folders, `global_hooks` the global configuration's
/// relative `core.hooksPath` values.
pub(crate) fn read(
    pointer: &Path,
    route: &Route,
    home: &Path,
    shared: &[PathBuf],
    global_hooks: &[(Vec<u8>, PathBuf)],
) -> Reading {
    let mut reading = Reading::default();
    reading.looked.routes.push(route.clone());
    let gitdir = route.leads_to.as_path();
    match std::fs::metadata(gitdir) {
        Ok(meta) if meta.is_dir() => {}
        // Git cannot use it; once a folder is there, this shows a change.
        Ok(_) => {
            reading.saw_now(gitdir);
            return reading;
        }
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            reading.saw_now(gitdir);
            return reading;
        }
        Err(error) => {
            reading.saw_now(gitdir);
            reading.fail(gitdir, error.to_string());
            return reading;
        }
    }
    let Some(common) = common_dir(gitdir, &mut reading, shared) else {
        return reading;
    };
    let mut bases = vec![pointer.parent().unwrap_or(pointer).to_owned()];
    let mut hooks_paths: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut queue: VecDeque<(Route, usize)> = VecDeque::new();
    for file in [common.join("config"), gitdir.join("config.worktree")] {
        let route = Route::outside(file, shared);
        if route.leads_to != route.named {
            // A link leads git elsewhere, maybe into a shared folder.
            reading.config_files.insert(route.leads_to.clone());
        }
        queue.push_back((route, 0));
    }
    let mut seen = BTreeSet::new();
    while let Some((route, depth)) = queue.pop_front() {
        // Git takes a relative include from the file as named, links or not.
        let named = route.named.clone();
        if !seen.insert(named.clone()) {
            continue;
        }
        if seen.len() > MAX_FILES {
            reading.fail(
                &route.leads_to,
                "more configuration files than the guard reads",
            );
            break;
        }
        let file = reading.looked.went(route);
        let Some(entries) = read_config(&file, &mut reading) else {
            continue;
        };
        let folder = named.parent().unwrap_or(Path::new("/"));
        for entry in &entries {
            let value = entry.value.as_deref();
            if is_include(&entry.name) {
                match value.and_then(|value| expand_path(value, folder, home)) {
                    Some(target) if depth < MAX_INCLUDE_DEPTH => {
                        let route = Route::outside(paths::normalize(&target), shared);
                        reading.config_files.insert(route.leads_to.clone());
                        queue.push_back((route, depth + 1));
                    }
                    Some(_) => reading.fail(&file, "includes nest deeper than git allows"),
                    None => reading.fail(&file, "includes a path the guard cannot resolve"),
                }
            } else if entry.name == b"core.hookspath" {
                match value {
                    Some(value) => hooks_paths.push((file.clone(), value.to_vec())),
                    None => reading.fail(&file, "core.hooksPath has no value"),
                }
            } else if entry.name == b"core.worktree"
                && let Some(tree) = value.and_then(|value| expand_path(value, gitdir, home))
            {
                // Git runs hooks at the top of the working tree it names, if it names one.
                bases.push(reading.follow(paths::normalize(&tree), shared));
            }
        }
    }
    // Relative hooks folders in the global configuration start from the same places.
    hooks_paths.extend(
        global_hooks
            .iter()
            .map(|(value, file)| (file.clone(), value.clone())),
    );
    for (file, value) in &hooks_paths {
        for base in &bases {
            match expand_path(value, base, home) {
                Some(dir) => {
                    let dir = reading.follow(paths::normalize(&dir), shared);
                    reading.hooks_dirs.insert(dir);
                }
                None => reading.fail(file, "core.hooksPath is a path the guard cannot resolve"),
            }
        }
        // Hooks for a push git receives run in the git folder.
        if let Some(dir) = bases::from_git_folder(gitdir, value, home) {
            let dir = reading.follow(dir, shared);
            reading.hooks_dirs.insert(dir);
        }
    }
    reading
}

/// The folder whose `config` git reads: a linked worktree's common folder, or the git folder.
fn common_dir(gitdir: &Path, reading: &mut Reading, shared: &[PathBuf]) -> Option<PathBuf> {
    let path = reading.follow(gitdir.join("commondir"), shared);
    match fsops::read(&path, MAX_POINTER) {
        Ok(Contents::Missing) => {
            reading.saw(&path, None);
            Some(gitdir.to_owned())
        }
        Ok(Contents::File { bytes, meta }) => {
            reading.saw(&path, Some(meta));
            let Some(named) = repo::commondir_named(gitdir, &bytes) else {
                reading.fail(&path, "not a path git can follow");
                return None;
            };
            let route = Route::followed(named);
            let common = route.leads_to.clone();
            reading.looked.routes.push(route);
            Some(common)
        }
        Ok(other) => {
            reading.saw(&path, meta_of(&other));
            reading.fail(&path, describe(&other));
            None
        }
        Err(error) => {
            reading.saw_now(&path);
            reading.fail(&path, error.to_string());
            None
        }
    }
}

/// A configuration file's entries as git reads them; `None` when it is missing (git reads
/// nothing then) or cannot be read as git would.
pub(crate) fn read_config(file: &Path, reading: &mut Reading) -> Option<Vec<Entry>> {
    match fsops::read(file, MAX_CONFIG) {
        Ok(Contents::Missing) => {
            reading.saw(file, None);
            None
        }
        Ok(Contents::File { bytes, meta }) => {
            reading.saw(file, Some(meta));
            match parse(&bytes) {
                Ok(entries) => Some(entries),
                Err(error) => {
                    reading.fail(file, format!("git cannot read it: {error}"));
                    None
                }
            }
        }
        Ok(other) => {
            reading.saw(file, meta_of(&other));
            reading.fail(file, describe(&other));
            None
        }
        Err(error) => {
            reading.saw_now(file);
            reading.fail(file, error.to_string());
            None
        }
    }
}

fn meta_of(contents: &Contents) -> Option<Meta> {
    match contents {
        Contents::Missing => None,
        Contents::File { meta, .. }
        | Contents::Link { meta, .. }
        | Contents::TooLarge(meta)
        | Contents::Other(meta) => Some(*meta),
    }
}

fn describe(contents: &Contents) -> &'static str {
    match contents {
        Contents::Link { .. } => "a link, which the guard does not follow",
        Contents::TooLarge(_) => "larger than the guard reads",
        _ => "not a regular file",
    }
}

/// Reads what git uses through `pointer`, a `.git` file or link the user's own that leads
/// out of the folder, and guards what that sends git back to in this folder; other folders
/// guard their part in [`check_outside`]. While an account can change the folder, a pointer
/// whose configuration cannot be read as git reads it is taken out.
pub(super) fn follow(env: &mut Env<'_>, pointer: &Path, repo: &Path, route: &Route) {
    let reading = read(pointer, route, env.home, env.shared, env.global_hooks);
    let source = Source::Pointer(pointer.to_owned());
    let key = (env.folder.to_owned(), source.clone());
    let mut outside = Outside {
        repo: repo.to_owned(),
        hooks_dirs: reading.hooks_dirs,
        config_files: reading.config_files,
        looked: Arc::new(reading.looked),
    };
    let before = env.outside.get(&key);
    if reading.problem.is_some()
        && let Some(before) = before
    {
        // What cannot be read now may still say what it said before.
        outside.keep_from(before);
    }
    if before.is_none_or(|before| outside.leads_elsewhere_than(before)) {
        env.redirected.push(key.clone());
    }
    guard_inside(env, &source, &outside);
    env.outside.insert(key, outside);
    let Some((path, reason)) = reading.problem else {
        return;
    };
    if env.since.is_none() {
        tracing::debug!(path = %path.display(), %reason, "cannot read configuration a shared repository uses");
        return;
    }
    links::take_out(env, pointer, repo, &route.leads_to);
    let detail = format!(
        "git reads this through {}, which was taken out: {reason}",
        pointer.display()
    );
    env.failed(repo, &path, &detail);
}

/// Forgets where `source`, which no longer leads out of the folder, sent git.
pub(super) fn forget(env: &mut Env<'_>, source: Source) {
    env.outside.remove(&(env.folder.to_owned(), source));
}

/// Guards what anything in any folder sends git to in this one.
pub(crate) fn check_outside(env: &mut Env<'_>) {
    let found: Vec<(Key, Outside)> = env
        .outside
        .iter()
        .filter(|(_, outside)| outside.reaches(env.folder))
        .map(|(key, outside)| (key.clone(), outside.clone()))
        .collect();
    for (key, outside) in found {
        let led_out = guard_inside(env, &key.1, &outside);
        if led_out.iter().any(|dir| !outside.hooks_dirs.contains(dir)) {
            env.redirected.push(key);
        }
    }
}

/// Guards what `source`, in whichever folder, sends git to in this one. Returns the hooks
/// folders elsewhere that the user's own links here lead to.
pub(crate) fn guard_inside(env: &mut Env<'_>, source: &Source, outside: &Outside) -> Vec<PathBuf> {
    let owner = Owner::Repo(source.path().to_owned());
    for file in &outside.config_files {
        if paths::is_inside(file, env.folder) {
            check_config_for(env, file, &outside.repo, &owner);
        }
    }
    env.led_out.clear();
    for dir in &outside.hooks_dirs {
        if paths::is_inside(dir, env.folder) {
            check_hooks_for(env, dir, &outside.repo, &owner);
        }
    }
    std::mem::take(&mut env.led_out)
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    struct Tree {
        _dir: tempfile::TempDir,
        root: PathBuf,
    }

    impl Tree {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            Self { _dir: dir, root }
        }

        fn write(&self, relative: &str, text: &str) -> PathBuf {
            let path = self.root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        }
    }

    fn read_at(pointer: &Path, gitdir: &Path, home: &Path) -> Reading {
        read_in(pointer, gitdir, home, &[])
    }

    fn read_in(pointer: &Path, gitdir: &Path, home: &Path, shared: &[PathBuf]) -> Reading {
        read(
            pointer,
            &Route::followed(gitdir.to_owned()),
            home,
            shared,
            &[],
        )
    }

    fn registered(reading: Reading) -> Outside {
        Outside {
            looked: Arc::new(reading.looked),
            ..Outside::default()
        }
    }

    #[test]
    fn hooks_folders_start_at_the_working_tree_and_includes_are_followed() {
        let tree = Tree::new();
        let home = tree.root.join("home");
        tree.write(
            "ext/repo.git/config",
            "[core]\n\thooksPath = .githooks\n[include]\n\tpath = team.gitconfig\n\
             [includeIf \"gitdir:/x/\"]\n\tpath = ~/more.gitconfig\n",
        );
        tree.write(
            "ext/repo.git/team.gitconfig",
            "[core]\n\thooksPath = /shared/hooks\n",
        );
        tree.write(
            "home/more.gitconfig",
            "[include]\n\tpath = /shared/team.gitconfig\n",
        );
        let pointer = tree.root.join("shared/app/.git");

        let reading = read_at(&pointer, &tree.root.join("ext/repo.git"), &home);

        assert_eq!(reading.problem, None);
        assert_eq!(
            reading.hooks_dirs,
            BTreeSet::from([
                tree.root.join("shared/app/.githooks"),
                tree.root.join("ext/repo.git/.githooks"),
                PathBuf::from("/shared/hooks"),
            ])
        );
        assert_eq!(
            reading.config_files,
            BTreeSet::from([
                tree.root.join("ext/repo.git/team.gitconfig"),
                home.join("more.gitconfig"),
                PathBuf::from("/shared/team.gitconfig"),
            ])
        );
        let read: Vec<&PathBuf> = reading.looked.files.iter().map(|(path, _)| path).collect();
        assert!(read.contains(&&tree.root.join("ext/repo.git/commondir")));
        assert!(read.contains(&&tree.root.join("ext/repo.git/config.worktree")));
    }

    #[test]
    fn relative_global_hooks_folders_start_at_the_same_places() {
        let tree = Tree::new();
        tree.write("ext/repo.git/config", "[user]\n\tname = Someone\n");
        let pointer = tree.root.join("shared/app/.git");
        let global = [(b".githooks".to_vec(), tree.root.join("home/.gitconfig"))];

        let reading = read(
            &pointer,
            &Route::followed(tree.root.join("ext/repo.git")),
            &tree.root.join("home"),
            &[],
            &global,
        );

        assert_eq!(reading.problem, None);
        assert_eq!(
            reading.hooks_dirs,
            BTreeSet::from([
                tree.root.join("shared/app/.githooks"),
                tree.root.join("ext/repo.git/.githooks"),
            ])
        );
    }

    #[test]
    fn a_linked_worktree_reads_the_common_configuration_and_its_own() {
        let tree = Tree::new();
        tree.write("main/.git/config", "[core]\n\thooksPath = hooks-here\n");
        tree.write("main/.git/worktrees/wt/commondir", "../..\n");
        tree.write(
            "main/.git/worktrees/wt/config.worktree",
            "[core]\n\thooksPath = /abs/hooks\n\tworktree = ../../../../elsewhere\n",
        );
        let pointer = tree.root.join("wt/.git");

        let reading = read_at(
            &pointer,
            &tree.root.join("main/.git/worktrees/wt"),
            &tree.root,
        );

        assert_eq!(reading.problem, None);
        assert_eq!(
            reading.hooks_dirs,
            BTreeSet::from([
                tree.root.join("wt/hooks-here"),
                tree.root.join("elsewhere/hooks-here"),
                tree.root.join("main/.git/worktrees/wt/hooks-here"),
                PathBuf::from("/abs/hooks"),
            ])
        );
    }

    #[test]
    fn what_cannot_be_read_as_git_reads_it_is_a_problem() {
        let tree = Tree::new();
        // Links count when they are in a shared folder: here everything is.
        let shared = [tree.root.clone()];
        let pointer = tree.root.join("shared/app/.git");
        let real = tree.write("real.gitconfig", "[core]\n\thooksPath = .githooks\n");
        std::fs::create_dir_all(tree.root.join("linked")).unwrap();
        std::os::unix::fs::symlink(&real, tree.root.join("linked/config")).unwrap();
        tree.write("broken/config", "[core\n");
        tree.write("deep/config", "[include]\n\tpath = ~other/x\n");
        tree.write("bare/config", "[core]\n\thooksPath\n");
        let big = "#".repeat(usize::try_from(MAX_CONFIG).unwrap() + 1);
        tree.write("big/config", &big);
        tree.write("odd/commondir", "\n");
        for (gitdir, file) in [
            ("linked", "linked/config"),
            ("broken", "broken/config"),
            ("deep", "deep/config"),
            ("bare", "bare/config"),
            ("big", "big/config"),
            ("odd", "odd/commondir"),
        ] {
            let reading = read_in(&pointer, &tree.root.join(gitdir), &tree.root, &shared);
            let problem = reading.problem.map(|(path, _)| path);
            assert_eq!(problem, Some(tree.root.join(file)), "{gitdir}");
        }

        for gone in [
            tree.root.join("nothing"),
            tree.root.join("real.gitconfig/below"),
        ] {
            let missing = read_at(&pointer, &gone, &tree.root);
            assert_eq!(missing.problem, None);
            assert!(missing.hooks_dirs.is_empty());
            assert_eq!(missing.looked.files, vec![(gone, Ok(None))]);
        }
    }

    #[test]
    fn a_git_folder_that_is_not_one_yet_is_read_again_once_it_is() {
        let tree = Tree::new();
        let pointer = tree.root.join("shared/app/.git");
        let gitdir = tree.write("main/.git/worktrees/wt", "not a folder\n");

        let reading = read_at(&pointer, &gitdir, &tree.root);
        assert_eq!(reading.problem, None);
        let outside = registered(reading);
        assert!(!outside.looked.is_stale(&[]));

        std::fs::remove_file(&gitdir).unwrap();
        tree.write("main/.git/worktrees/wt/commondir", "../..\n");
        assert!(outside.looked.is_stale(&[]));
    }

    #[test]
    fn a_link_on_the_way_that_leads_elsewhere_means_reading_again() {
        let tree = Tree::new();
        let pointer = tree.root.join("shared/app/.git");
        tree.write("main/.git/worktrees/wt/commondir", "../..\n");
        tree.write("main/.git/config", "");
        tree.write("other/.git/config", "[core]\n\thooksPath = .other-hooks\n");
        let worktrees = tree.root.join("main/.git/worktrees");
        std::os::unix::fs::symlink("wt", worktrees.join("link")).unwrap();

        let outside = registered(read_at(&pointer, &worktrees.join("link"), &tree.root));
        assert!(!outside.looked.is_stale(&[]));

        std::fs::remove_file(worktrees.join("link")).unwrap();
        std::os::unix::fs::symlink("../../other/.git", worktrees.join("link")).unwrap();
        assert!(outside.looked.is_stale(&[]));
    }

    #[test]
    fn a_link_above_a_file_that_was_not_there_means_reading_again() {
        let tree = Tree::new();
        let pointer = tree.root.join("shared/app/.git");
        let gitdir = tree.root.join("ext/repo.git");
        tree.write("ext/repo.git/config", "[include]\n\tpath = sub/extra.inc\n");
        tree.write("elsewhere/extra.inc", "[core]\n\thooksPath = /x\n");

        for shared in [vec![], vec![tree.root.clone()]] {
            let outside = registered(read_in(&pointer, &gitdir, &tree.root, &shared));
            assert!(!outside.looked.is_stale(&shared));

            std::os::unix::fs::symlink(tree.root.join("elsewhere"), gitdir.join("sub")).unwrap();
            assert!(outside.looked.is_stale(&shared));
            std::fs::remove_file(gitdir.join("sub")).unwrap();
        }
    }

    #[test]
    fn links_outside_shared_folders_are_followed_as_git_follows_them() {
        let tree = Tree::new();
        let home = tree.root.join("home");
        let shared = [tree.root.join("shared")];
        let pointer = tree.root.join("shared/app/.git");
        let link = |target: &str, at: &str| {
            std::os::unix::fs::symlink(target, tree.root.join(at)).unwrap();
        };
        // Kept by a dotfiles tool: the git folder's configuration and a file it includes.
        tree.write(
            "home/dotfiles/repo.gitconfig",
            "[include]\n\tpath = ~/.gitconfig-work\n",
        );
        tree.write(
            "home/dotfiles/work.gitconfig",
            "[core]\n\thooksPath = .githooks\n[include]\n\tpath = team/extra.inc\n",
        );
        std::fs::create_dir_all(tree.root.join("ext/repo.git")).unwrap();
        link("../../home/dotfiles/repo.gitconfig", "ext/repo.git/config");
        link("dotfiles/work.gitconfig", "home/.gitconfig-work");
        // Taken from the file as named, `team` is next to the link: a link into a shared
        // folder.
        tree.write("shared/team/extra.inc", "[core]\n\thooksPath = ~/hooks/x\n");
        link("../shared/team", "home/team");
        link("../shared/hooks", "home/hooks");

        let reading = read_in(&pointer, &tree.root.join("ext/repo.git"), &home, &shared);

        assert_eq!(reading.problem, None);
        assert_eq!(
            reading.config_files,
            BTreeSet::from([
                tree.root.join("home/dotfiles/repo.gitconfig"),
                tree.root.join("home/dotfiles/work.gitconfig"),
                tree.root.join("shared/team/extra.inc"),
            ])
        );
        assert_eq!(
            reading.hooks_dirs,
            BTreeSet::from([
                tree.root.join("shared/app/.githooks"),
                tree.root.join("ext/repo.git/.githooks"),
                tree.root.join("shared/hooks/x"),
            ])
        );

        let outside = registered(reading);
        assert!(!outside.looked.is_stale(&shared));
        std::fs::remove_file(home.join("hooks")).unwrap();
        link("../elsewhere", "home/hooks");
        assert!(outside.looked.is_stale(&shared));
    }

    #[test]
    fn includes_nested_deeper_than_git_allows_are_a_problem() {
        let tree = Tree::new();
        // Git reads ten levels of includes, and refuses an eleventh file that is there.
        for depth in 0..=MAX_INCLUDE_DEPTH + 1 {
            let name = match depth {
                0 => "config".to_owned(),
                _ => format!("{depth}.gitconfig"),
            };
            let next = depth + 1;
            tree.write(
                &format!("gitdir/{name}"),
                &format!("[include]\n\tpath = {next}.gitconfig\n"),
            );
        }
        let reading = read_at(
            &tree.root.join("app/.git"),
            &tree.root.join("gitdir"),
            &tree.root,
        );
        let problem = reading.problem.map(|(path, _)| path);
        assert_eq!(
            problem,
            Some(
                tree.root
                    .join(format!("gitdir/{MAX_INCLUDE_DEPTH}.gitconfig"))
            )
        );
    }
}
