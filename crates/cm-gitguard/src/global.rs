//! The user's global git configuration can point every repository at hooks or configuration
//! kept in a shared folder, and can itself be kept in one. Those apply on the Mac whatever
//! repository git runs in, so they are guarded like a repository's own.

use std::collections::{BTreeSet, VecDeque};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use crate::check::outside::{Looked, Route, stamp};
use crate::config::parse::{Entry, parse};
use crate::config::value::expand_path;
use crate::config::{includes, values};
use crate::paths;

const MAX_FILE: u64 = 1024 * 1024;
const MAX_DEPTH: usize = 10;
/// Files read at most; git has no such limit, so more counts as not read.
const MAX_FILES: usize = 64;
/// Of a value git takes only the last of, the last ones in each file that count: no account
/// makes the guard look after more folders than it can.
const MAX_VALUES: usize = 128;
/// At most this many relative `core.hooksPath` values are remembered while folders are in
/// epochs.
const MAX_REMEMBERED_HOOKS: usize = 64;

/// Where the global configuration sends git, each path with the file that names it (a
/// global file names itself), and what was read to find out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GlobalPaths {
    pub(crate) config_files: Vec<(PathBuf, PathBuf)>,
    pub(crate) hooks_dirs: Vec<(PathBuf, PathBuf)>,
    /// Relative `core.hooksPath` values, each with the file it is read from (where links
    /// outside shared folders lead): git takes them from where it runs a repository's hooks,
    /// so they name a folder in every repository.
    pub(crate) relative_hooks: Vec<(Vec<u8>, PathBuf)>,
    /// What was looked at: a change means reading again.
    pub(crate) looked: Arc<Looked>,
    /// The files did not answer when they were to be read again.
    pub(crate) is_due: bool,
    /// Some file git would read could not be read as git reads it.
    is_partial: bool,
}

impl GlobalPaths {
    /// Whether git is sent anywhere `before` did not send it, or no longer sent somewhere.
    pub(crate) fn leads_elsewhere_than(&self, before: &Self) -> bool {
        self.config_files != before.config_files
            || self.hooks_dirs != before.hooks_dirs
            || self.relative_hooks != before.relative_hooks
    }

    /// When not everything could be read, what was found before may still hold.
    pub(crate) fn keep_from(&mut self, before: &Self) {
        if !self.is_partial {
            return;
        }
        for path in &before.config_files {
            if !self.config_files.contains(path) {
                self.config_files.push(path.clone());
            }
        }
        for path in &before.hooks_dirs {
            if !self.hooks_dirs.contains(path) {
                self.hooks_dirs.push(path.clone());
            }
        }
        for value in &before.relative_hooks {
            if !self.relative_hooks.contains(value) {
                self.relative_hooks.push(value.clone());
            }
        }
    }

    /// Where `named` leads once links outside shared folders are followed, as git follows
    /// them.
    fn follow(&mut self, named: &Path, shared: &[PathBuf]) -> PathBuf {
        let route = Route::outside(named.to_owned(), shared);
        Arc::make_mut(&mut self.looked).went(route)
    }

    /// A configuration file's entries as git reads them; `None` when it is missing (git
    /// reads nothing then) or cannot be read.
    fn read_config(&mut self, file: &Path) -> Option<Vec<Entry>> {
        Arc::make_mut(&mut self.looked)
            .files
            .push((file.to_owned(), stamp(file)));
        match read_followed(file) {
            Ok(Some(bytes)) => match parse(&bytes) {
                Ok(entries) => Some(entries),
                Err(_) => {
                    self.is_partial = true;
                    None
                }
            },
            Ok(None) => None,
            Err(error) => {
                tracing::debug!(%error, path = %file.display(), "cannot read the global git configuration");
                self.is_partial = true;
                None
            }
        }
    }
}

/// The relative `core.hooksPath` values repositories' hooks folders are taken from. While
/// some folder is in an epoch: the user's own, without limit (those read from files outside
/// shared folders, and those the baselines of files in them approve), and the others seen
/// since, the first [`MAX_REMEMBERED_HOOKS`] of them. Always: those the global configuration
/// gives now. A value changed for a moment leaves out no folder git may run hooks from once
/// it is back.
#[derive(Debug, Default)]
pub(crate) struct RememberedHooks {
    own: Vec<(Vec<u8>, PathBuf)>,
    others: Vec<(Vec<u8>, PathBuf)>,
}

impl RememberedHooks {
    /// Notes `own`, the user's own values, then the others the global configuration gave
    /// before and gives now; says whether any was new.
    pub(crate) fn remember(
        &mut self,
        own: &[(Vec<u8>, PathBuf)],
        before: &GlobalPaths,
        now: &GlobalPaths,
    ) -> bool {
        let known = self.own.len() + self.others.len();
        for (value, file) in own {
            if !self.own.iter().any(|(seen, _)| seen == value) {
                self.own.push((value.clone(), file.clone()));
            }
        }
        for (value, file) in before.relative_hooks.iter().chain(&now.relative_hooks) {
            if self.others.len() < MAX_REMEMBERED_HOOKS
                && !self
                    .own
                    .iter()
                    .chain(&self.others)
                    .any(|(seen, _)| seen == value)
            {
                self.others.push((value.clone(), file.clone()));
            }
        }
        self.own.len() + self.others.len() > known
    }

    /// Once no folder is in an epoch.
    pub(crate) fn forget(&mut self) {
        self.own.clear();
        self.others.clear();
    }

    /// The values in use, with `global` the configuration as read last.
    pub(crate) fn in_use(&self, global: &GlobalPaths) -> Vec<(Vec<u8>, PathBuf)> {
        let mut values: Vec<(Vec<u8>, PathBuf)> = Vec::new();
        for (value, file) in self
            .own
            .iter()
            .chain(&self.others)
            .chain(&global.relative_hooks)
        {
            if !values.iter().any(|(seen, _)| seen == value) {
                values.push((value.clone(), file.clone()));
            }
        }
        values
    }
}

/// The global configuration files git reads for this user.
pub(crate) fn global_files(home: &Path) -> Vec<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    vec![home.join(".gitconfig"), xdg.join("git/config")]
}

/// Reads the global configuration (and what it includes) for the configuration files, hooks
/// folders and template folders git uses through it; `shared` are the guarded folders.
/// Relative hooks paths are kept as written, for each repository to resolve; relative
/// template paths depend on where git runs, so only absolute ones (and `~/`) count. Every
/// path is taken where it leads once links outside shared folders are followed.
pub(crate) fn read(home: &Path, files: &[PathBuf], shared: &[PathBuf]) -> GlobalPaths {
    let mut found = GlobalPaths::default();
    let mut seen = BTreeSet::new();
    // Each file as git names it (a relative include starts there, links or not), the file
    // naming it, and how deeply it is included.
    let mut queue: VecDeque<(PathBuf, PathBuf, usize)> = files
        .iter()
        .map(|file| (file.clone(), file.clone(), 0))
        .collect();
    while let Some((named, source, depth)) = queue.pop_front() {
        if !seen.insert(named.clone()) {
            continue;
        }
        if seen.len() > MAX_FILES {
            found.is_partial = true;
            break;
        }
        let file = found.follow(&named, shared);
        found.config_files.push((file.clone(), source));
        if depth > MAX_DEPTH {
            // Git stops before reading it.
            continue;
        }
        let Some(entries) = found.read_config(&file) else {
            continue;
        };
        for value in last_values(&entries, b"core.hookspath") {
            if let Some(dir) = absolute(value, home) {
                let dir = found.follow(&dir, shared);
                found.hooks_dirs.push((dir, named.clone()));
            } else if is_relative(value) {
                found.relative_hooks.push((value.to_vec(), file.clone()));
            }
        }
        for value in last_values(&entries, b"init.templatedir") {
            if let Some(dir) = absolute(value, home) {
                let hooks = found.follow(&dir.join("hooks"), shared);
                found.hooks_dirs.push((hooks, named.clone()));
                let config = found.follow(&dir.join("config"), shared);
                found.config_files.push((config, named.clone()));
            }
        }
        for target in includes(&entries, &named, home) {
            queue.push_back((paths::normalize(&target), named.clone(), depth + 1));
        }
    }
    found
}

/// The relative `core.hooksPath` values in the file at `path`, as [`read`] takes them.
pub(crate) fn relative_hooks(path: &Path) -> Vec<Vec<u8>> {
    let Ok(Some(bytes)) = read_followed(path) else {
        return Vec::new();
    };
    let Ok(entries) = parse(&bytes) else {
        return Vec::new();
    };
    last_values(&entries, b"core.hookspath")
        .into_iter()
        .filter(|value| is_relative(value))
        .map(<[u8]>::to_vec)
        .collect()
}

fn last_values<'a>(entries: &'a [Entry], name: &[u8]) -> Vec<&'a [u8]> {
    let mut found = values(entries, name);
    found.drain(..found.len().saturating_sub(MAX_VALUES));
    found
}

/// A file's contents, links followed as git follows them; `None` when nothing is there.
/// Only a regular file up to the limit is opened and read; opening never blocks (on a FIFO
/// put there meanwhile) or takes a terminal.
fn read_followed(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let is_missing = |error: &io::Error| {
        matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    };
    let not_read = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular file within the size the guard reads",
        )
    };
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_FILE => {}
        Ok(_) => return Err(not_read()),
        Err(error) if is_missing(&error) => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if is_missing(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(not_read());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "larger than the guard reads",
        ));
    }
    Ok(Some(bytes))
}

/// A path git takes from where it runs: neither rooted nor on a drive, nor written with `~`
/// or `%(prefix)`.
pub(crate) fn is_relative(value: &[u8]) -> bool {
    if value.is_empty() || value.starts_with(b"~") || value.starts_with(b"%(") {
        return false;
    }
    crate::path_text::decode(value).is_ok_and(|raw| {
        let path = Path::new(raw);
        !path.has_root() && !matches!(path.components().next(), Some(Component::Prefix(_)))
    })
}

fn absolute(value: &[u8], home: &Path) -> Option<PathBuf> {
    let raw = crate::path_text::decode(value).ok()?;
    if !(Path::new(raw).is_absolute() || value.starts_with(b"~/")) {
        return None;
    }
    expand_path(value, home, home).map(|path| paths::normalize(&path))
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn symlink(target: &str, at: &Path) {
        std::os::unix::fs::symlink(target, at).unwrap();
    }

    #[test]
    fn follows_the_global_configuration_to_hooks_templates_and_includes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::write(
            home.join(".gitconfig"),
            "[core]\n\thooksPath = ~/Dev/hooks\n[include]\n\tpath = Dev/extra.gitconfig\n",
        )
        .unwrap();
        std::fs::create_dir(home.join("Dev")).unwrap();
        std::fs::write(
            home.join("Dev/extra.gitconfig"),
            "[init]\n\ttemplateDir = /opt/templates\n[core]\n\thooksPath = relative\n",
        )
        .unwrap();
        let found = read(&home, &[home.join(".gitconfig")], &[]);
        let gitconfig = home.join(".gitconfig");
        let extra = home.join("Dev/extra.gitconfig");
        assert_eq!(
            found.hooks_dirs,
            [
                (home.join("Dev/hooks"), gitconfig.clone()),
                (PathBuf::from("/opt/templates/hooks"), extra.clone()),
            ]
        );
        assert_eq!(
            found.config_files,
            [
                (gitconfig.clone(), gitconfig.clone()),
                (extra.clone(), gitconfig),
                (PathBuf::from("/opt/templates/config"), extra.clone()),
            ]
        );
        assert_eq!(found.relative_hooks, [(b"relative".to_vec(), extra)]);
        assert!(!found.is_partial);
    }

    #[test]
    fn of_very_many_hooks_paths_in_a_file_the_last_ones_count() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let gitconfig = home.join(".gitconfig");
        let lines: String = (0..1000)
            .map(|n| format!("\thooksPath = .hooks{n}\n\thooksPath = /hooks/{n}\n"))
            .collect();
        std::fs::write(&gitconfig, format!("[core]\n{lines}")).unwrap();

        let found = read(&home, std::slice::from_ref(&gitconfig), &[]);
        assert_eq!(found.relative_hooks.len(), MAX_VALUES / 2);
        assert_eq!(found.hooks_dirs.len(), MAX_VALUES / 2);
        let last = (b".hooks999".to_vec(), gitconfig.clone());
        assert_eq!(found.relative_hooks.last(), Some(&last));
        assert_eq!(relative_hooks(&gitconfig).last(), Some(&last.0));
    }

    #[test]
    fn relative_hooks_paths_are_kept_for_each_repository() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let gitconfig = home.join(".gitconfig");
        std::fs::write(
            &gitconfig,
            "[core]\n\thooksPath = .githooks\n\thooksPath = ~other/hooks\n\
             \thooksPath = %(prefix)/hooks\n\thooksPath = ~/hooks\n",
        )
        .unwrap();
        let before = read(&home, std::slice::from_ref(&gitconfig), &[]);
        assert_eq!(
            before.relative_hooks,
            [(b".githooks".to_vec(), gitconfig.clone())]
        );
        assert_eq!(before.hooks_dirs, [(home.join("hooks"), gitconfig.clone())]);

        std::fs::write(&gitconfig, "[core]\n\thooksPath = ~/hooks\n").unwrap();
        let mut found = read(&home, std::slice::from_ref(&gitconfig), &[]);
        assert!(found.relative_hooks.is_empty());
        assert!(found.leads_elsewhere_than(&before));
        // Only when something could not be read does what was found before still hold.
        found.keep_from(&before);
        assert!(found.relative_hooks.is_empty());
        found.is_partial = true;
        found.keep_from(&before);
        assert_eq!(found.relative_hooks, before.relative_hooks);
    }

    #[test]
    fn values_in_use_while_folders_are_in_epochs_only_grow() {
        let named = |value: &str| (value.as_bytes().to_vec(), PathBuf::from("/home/.gitconfig"));
        let giving = |values: &[&str]| GlobalPaths {
            relative_hooks: values.iter().map(|value| named(value)).collect(),
            ..GlobalPaths::default()
        };
        let own = giving(&[".githooks"]);
        let mut hooks = RememberedHooks::default();
        assert_eq!(hooks.in_use(&own), [named(".githooks")]);

        // The value is changed for a moment, then put back.
        assert!(hooks.remember(&[], &own, &giving(&[".x"])));
        assert_eq!(
            hooks.in_use(&giving(&[".x"])),
            [named(".githooks"), named(".x")]
        );
        assert!(!hooks.remember(&[], &giving(&[".x"]), &own));
        assert_eq!(hooks.in_use(&own), [named(".githooks"), named(".x")]);

        // Past the limit, another value counts only while it is given.
        let many: Vec<String> = (0..MAX_REMEMBERED_HOOKS)
            .map(|n| format!(".h{n}"))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(hooks.remember(&[], &own, &giving(&many)));
        assert!(!hooks.remember(&[], &own, &giving(&[".late"])));
        let in_use = hooks.in_use(&giving(&[".late"]));
        assert_eq!(in_use.len(), MAX_REMEMBERED_HOOKS + 1);
        assert_eq!(in_use[..2], [named(".githooks"), named(".x")]);
        assert_eq!(in_use.last(), Some(&named(".late")));
        assert!(!hooks.in_use(&own).contains(&named(".late")));

        // The user's own values count however many others came first.
        hooks.forget();
        assert!(hooks.remember(&[], &GlobalPaths::default(), &giving(&many)));
        assert!(hooks.remember(&[named(".mine")], &giving(&many), &own));
        let in_use = hooks.in_use(&giving(&[".x"]));
        assert_eq!(in_use[0], named(".mine"));
        assert!(in_use.contains(&named(".x")));
        assert!(!in_use.contains(&named(".githooks")));

        hooks.forget();
        assert_eq!(hooks.in_use(&own), [named(".githooks")]);
    }

    #[test]
    fn links_outside_shared_folders_are_followed_to_where_git_goes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("home");
        let shared = [root.join("shared")];
        for folder in ["home", "shared/dotfiles", "shared/team", "shared/other"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        // A dotfiles tool links the global file into a shared folder.
        std::fs::write(
            root.join("shared/dotfiles/gitconfig"),
            "[include]\n\tpath = ~/team/extra.inc\n[core]\n\thooksPath = ~/hooks\n\
             [init]\n\ttemplateDir = ~/tpl\n",
        )
        .unwrap();
        symlink("../shared/dotfiles/gitconfig", &home.join(".gitconfig"));
        std::fs::write(
            root.join("shared/team/extra.inc"),
            "[include]\n\tpath = more.inc\n",
        )
        .unwrap();
        symlink("../shared/team", &home.join("team"));
        symlink("../shared/hooks", &home.join("hooks"));
        symlink("../shared/tpl", &home.join("tpl"));
        let gitconfig = home.join(".gitconfig");

        let found = read(&home, std::slice::from_ref(&gitconfig), &shared);

        assert_eq!(
            found.config_files,
            [
                (root.join("shared/dotfiles/gitconfig"), gitconfig.clone()),
                (root.join("shared/tpl/config"), gitconfig.clone()),
                (root.join("shared/team/extra.inc"), gitconfig.clone()),
                // Relative to the file as git names it.
                (
                    root.join("shared/team/more.inc"),
                    home.join("team/extra.inc")
                ),
            ]
        );
        assert_eq!(
            found.hooks_dirs,
            [
                (root.join("shared/hooks"), gitconfig.clone()),
                (root.join("shared/tpl/hooks"), gitconfig),
            ]
        );
        assert!(!found.looked.is_stale(&shared));

        std::fs::remove_file(home.join("team")).unwrap();
        symlink("../shared/other", &home.join("team"));
        assert!(found.looked.is_stale(&shared));
        let moved = read(&home, &[home.join(".gitconfig")], &shared);
        assert!(moved.leads_elsewhere_than(&found));
    }

    #[test]
    fn a_changed_or_new_file_outside_shared_folders_means_reading_again() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let files = [home.join(".gitconfig"), home.join(".config/git/config")];
        std::fs::write(&files[0], "[user]\n\tname = Someone\n").unwrap();

        let found = read(&home, &files, &[]);
        assert!(!found.looked.is_stale(&[]));
        std::fs::create_dir_all(home.join(".config/git")).unwrap();
        std::fs::write(&files[1], "[core]\n\thooksPath = /x\n").unwrap();
        assert!(found.looked.is_stale(&[]));

        let found = read(&home, &files, &[]);
        assert!(!found.looked.is_stale(&[]));
        std::fs::write(&files[0], "[user]\n\tname = Someone Else\n").unwrap();
        assert!(found.looked.is_stale(&[]));
    }

    #[test]
    fn what_cannot_be_read_leaves_what_was_found_before() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let gitconfig = home.join(".gitconfig");
        std::fs::write(&gitconfig, "[include]\n\tpath = team.inc\n").unwrap();
        std::fs::write(home.join("team.inc"), "[core]\n\thooksPath = /team/hooks\n").unwrap();
        let before = read(&home, std::slice::from_ref(&gitconfig), &[]);
        let named = (PathBuf::from("/team/hooks"), home.join("team.inc"));
        assert_eq!(before.hooks_dirs, std::slice::from_ref(&named));

        std::fs::remove_file(home.join("team.inc")).unwrap();
        nix::unistd::mkfifo(
            &home.join("team.inc"),
            nix::sys::stat::Mode::from_bits_truncate(0o600),
        )
        .unwrap();
        // A FIFO is never waited on.
        let mut found = read(&home, std::slice::from_ref(&gitconfig), &[]);
        assert!(found.is_partial);
        assert!(found.hooks_dirs.is_empty());
        found.keep_from(&before);
        assert_eq!(found.hooks_dirs, std::slice::from_ref(&named));

        std::fs::remove_file(home.join("team.inc")).unwrap();
        std::fs::create_dir(home.join("team.inc")).unwrap();
        assert!(read(&home, std::slice::from_ref(&gitconfig), &[]).is_partial);
        std::fs::remove_dir(home.join("team.inc")).unwrap();
        let big = "#".repeat(usize::try_from(MAX_FILE).unwrap() + 1);
        std::fs::write(home.join("team.inc"), big).unwrap();
        assert!(read(&home, std::slice::from_ref(&gitconfig), &[]).is_partial);

        // A file that is not there says nothing: git reads nothing from it.
        std::fs::remove_file(home.join("team.inc")).unwrap();
        let mut found = read(&home, &[gitconfig], &[]);
        assert!(!found.is_partial);
        found.keep_from(&before);
        assert!(found.hooks_dirs.is_empty());
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    #[test]
    fn recognizes_drive_paths_and_tells_relative_hooks_paths_apart() {
        let home = Path::new("C:/Users/test");
        assert_eq!(
            absolute(b"C:/shared/hooks", home),
            Some(PathBuf::from("C:/shared/hooks"))
        );
        assert_eq!(
            absolute(b"~/hooks", home),
            Some(PathBuf::from("C:/Users/test/hooks"))
        );
        assert_eq!(absolute(b"relative/hooks", home), None);
        assert!(is_relative(b"relative/hooks"));
        for value in [&b"C:/shared/hooks"[..], b"C:hooks", b"\\hooks", b"/hooks"] {
            assert!(!is_relative(value), "{}", String::from_utf8_lossy(value));
        }
    }
}
