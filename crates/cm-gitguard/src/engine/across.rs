//! Following what a git folder names outside its shared folder: files its configuration
//! includes and folders its hooks run from. Each guarded folder they lead into checks its part
//! against its own baselines and epoch, and of a configuration file there only what those
//! approve is followed further; a file in no guarded folder is read as it is, since no account
//! can change it. Where that leads is kept in the registry, as for pointers
//! (`check::outside`), so the folders go on guarding it.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::Core;
use super::work::with_env;
use crate::check::outside::{self, Key, Looked, MAX_FILES, Outside, Reading, Source, read_config};
use crate::check::{
    self, Beyond, Include, MAX_INCLUDE_DEPTH, MAX_LINKS, Owner, Pass, check_config_for,
    from_git_folder,
};
use crate::config;
use crate::config::value::expand_path;
use crate::item::Report;
use crate::paths;

/// The round's record of what was checked in `other`, while it checks `folder`.
fn pass_in<'a>(pass: &'a mut Pass, folder: &Path, other: &Path) -> &'a mut Pass {
    if other == folder {
        pass
    } else {
        pass.elsewhere.entry(other.to_owned()).or_default()
    }
}

/// Follows what a git folder in `folder` names outside it, and guards all it leads to.
pub(super) fn follow(
    core: &mut Core,
    folder: &Path,
    beyond: Beyond,
    pass: &mut Pass,
    reports: &mut Vec<Report>,
) {
    let home = core.home.clone();
    let owner = Owner::Repo(beyond.gitdir.clone());
    let mut reading = Reading {
        hooks_dirs: beyond.hooks_dirs,
        looked: Looked {
            files: Vec::new(),
            routes: beyond.routes,
        },
        ..Reading::default()
    };
    let shared: Vec<PathBuf> = core.folders.keys().cloned().collect();
    let mut values: BTreeSet<Vec<u8>> = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut queue: VecDeque<Include> = beyond.includes.into();
    while let Some(include) = queue.pop_front() {
        if !seen.insert((include.named.clone(), include.leads_to.clone())) {
            continue;
        }
        if seen.len() > MAX_FILES {
            reading.fail(
                &include.named,
                "more configuration files than the guard reads",
            );
            break;
        }
        let Include {
            named,
            leads_to,
            depth,
        } = include;
        let file = leads_to.unwrap_or_else(|| reading.follow(named.clone(), &shared));
        reading.config_files.insert(file.clone());
        let holders: Vec<&PathBuf> = shared
            .iter()
            .filter(|other| paths::is_inside(&file, other))
            .collect();
        let includes = if holders.is_empty() {
            let Some(entries) = read_config(&file, &mut reading) else {
                continue;
            };
            values.extend(
                config::values(&entries, b"core.hookspath")
                    .into_iter()
                    .map(<[u8]>::to_vec),
            );
            config::includes(&entries, &named, &home)
        } else {
            // As it is before the checks: a change meanwhile means looking again.
            reading.saw_now(&file);
            let mut approved = Vec::new();
            for other in holders {
                let pass = pass_in(pass, folder, other);
                with_env(core, other, pass, reports, |env, _| {
                    approved.extend(check_config_for(env, &file, &beyond.repo, &owner));
                    let led_out = env.led_out.drain(..);
                    queue.extend(led_out.map(|file| Include::led_to(&named, file, depth)));
                });
            }
            values.extend(check::hooks_paths(&approved));
            check::include_targets(&approved, &named, &home)
        };
        if depth < MAX_INCLUDE_DEPTH {
            for target in includes {
                queue.push_back(Include::named(paths::normalize(&target), depth + 1));
            }
        }
    }
    for value in &values {
        let named = beyond
            .starts
            .iter()
            .filter_map(|start| expand_path(value, start, &home))
            .map(|dir| paths::normalize(&dir))
            .chain(from_git_folder(&beyond.gitdir, value, &home));
        for dir in named {
            let dir = reading.follow(dir, &shared);
            reading.hooks_dirs.insert(dir);
        }
    }

    let key = (folder.to_owned(), Source::GitDir(beyond.gitdir));
    let mut outside = Outside {
        repo: beyond.repo,
        hooks_dirs: reading.hooks_dirs,
        config_files: reading.config_files,
        looked: Arc::new(reading.looked),
    };
    if let Some((path, reason)) = reading.problem {
        tracing::debug!(path = %path.display(), %reason, "cannot read configuration a shared repository includes");
        if let Some(before) = core.outside.get(&key) {
            outside.keep_from(before);
        }
    }
    core.outside.insert(key.clone(), outside);
    guard(core, folder, &key, pass, reports);
}

/// Has every guarded folder that `key` sends git to check its part.
pub(super) fn guard(
    core: &mut Core,
    folder: &Path,
    key: &Key,
    pass: &mut Pass,
    reports: &mut Vec<Report>,
) {
    let Some(mut outside) = core.outside.get(key).cloned() else {
        return;
    };
    // Each turn follows one more of the user's own links from one folder into another.
    for _ in 0..MAX_LINKS {
        let reached: Vec<PathBuf> = core
            .folders
            .keys()
            .filter(|other| outside.reaches(other))
            .cloned()
            .collect();
        let known = outside.hooks_dirs.len();
        for other in &reached {
            let pass = pass_in(pass, folder, other);
            let led_out = with_env(core, other, pass, reports, |env, _| {
                outside::guard_inside(env, &key.1, &outside)
            });
            outside.hooks_dirs.extend(led_out.into_iter().flatten());
        }
        if outside.hooks_dirs.len() == known {
            break;
        }
    }
    core.outside.insert(key.clone(), outside);
}
