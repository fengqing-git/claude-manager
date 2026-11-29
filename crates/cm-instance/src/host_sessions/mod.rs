//! Per-account project-scoped Claude transcripts; exposed copies never contain other projects.

mod conflicts;
mod files;
mod paths;
mod raw;
mod records;
mod titles;
mod transfer;

use crate::spec::{DataPaths, Project};
use files::Directory;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, SystemTime};
use uuid::Uuid;

const ROOT: &str = "host-project-sessions";
const CURRENT: &str = "current";

#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct HostSessionRejections {
    pub invalid_records: usize,
    pub session_identifiers: usize,
    pub project_scope: usize,
    pub incomplete_records: usize,
    pub resource_limits: usize,
    pub changed_files: usize,
    pub unsafe_files: usize,
    pub io_errors: usize,
}

#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct HostSessionSyncReport {
    pub imported: usize,
    pub exported: usize,
    pub rejected: usize,
    pub conflicts: usize,
    pub titles_imported: usize,
    pub titles_exported: usize,
    pub reasons: HostSessionRejections,
}

impl HostSessionSyncReport {
    fn reject(&mut self, error: &io::Error) {
        self.rejected += 1;
        match error
            .get_ref()
            .and_then(|error| error.downcast_ref::<records::Rejection>())
        {
            Some(records::Rejection::Invalid) => self.reasons.invalid_records += 1,
            Some(records::Rejection::SessionId) => self.reasons.session_identifiers += 1,
            Some(records::Rejection::Scope) => self.reasons.project_scope += 1,
            Some(records::Rejection::Incomplete) => self.reasons.incomplete_records += 1,
            Some(records::Rejection::Limit) => self.reasons.resource_limits += 1,
            Some(records::Rejection::Changed) => self.reasons.changed_files += 1,
            None if error.kind() == io::ErrorKind::PermissionDenied => {
                self.reasons.unsafe_files += 1
            }
            None => self.reasons.io_errors += 1,
        }
    }
}

pub fn host_session_directory(paths: &DataPaths, id: Uuid) -> PathBuf {
    paths
        .instances
        .join(id.to_string())
        .join(ROOT)
        .join(CURRENT)
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    identity: (u64, u64),
    len: u64,
    modified: Option<SystemTime>,
}
struct Cached {
    source: Stamp,
    scope: Vec<Project>,
    target: PathBuf,
    target_stamp: Stamp,
    /// Where the conversation started, on this computer.
    cwd: PathBuf,
    /// A conflict was found and its copy still has to catch up with `source`.
    unpreserved: bool,
}

#[derive(Default)]
pub struct HostSessionSync {
    stamps: HashMap<PathBuf, Cached>,
    titles: HashMap<PathBuf, titles::Baseline>,
    /// Conflict copies already reported as over the limit, so the warning is logged once.
    over_limit: HashSet<String>,
    /// Working files of an interrupted run can only predate the first synchronization.
    leftovers_removed: bool,
    #[cfg(test)]
    clock_skew: Duration,
}

impl HostSessionSync {
    pub fn sync(
        &mut self,
        paths: &DataPaths,
        id: Uuid,
        projects: &[Project],
    ) -> io::Result<HostSessionSyncReport> {
        self.sync_until(paths, id, projects, &AtomicBool::new(false))
    }

    /// Like [`Self::sync`], but gives up with [`io::ErrorKind::Interrupted`] soon after `stop`
    /// is set: between two transcripts, or while another account synchronizes. Transcripts
    /// handled by then stay handled.
    pub fn sync_until(
        &mut self,
        paths: &DataPaths,
        id: Uuid,
        projects: &[Project],
        stop: &AtomicBool,
    ) -> io::Result<HostSessionSyncReport> {
        let _lock = exclusive(stop)?;
        let (current, archive, projects) = open(paths, id, projects)?;
        if !self.leftovers_removed {
            conflicts::remove_leftovers(&archive);
            self.leftovers_removed = true;
        }
        let mut report = HostSessionSyncReport::default();
        self.revoke(&current, &archive, &projects, Some(stop), &mut report)?;
        let host = match Directory::open(&paths.mac_conversations) {
            Ok(host) => host,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                cm_platform::create_private_dir(&paths.mac_conversations)
                    .map_err(io::Error::other)?;
                Directory::open(&paths.mac_conversations)?
            }
            Err(error) => return Err(error),
        };
        self.transfer(
            &host,
            &current,
            &archive,
            &projects,
            false,
            stop,
            &mut report,
        )?;
        self.transfer(
            &current,
            &host,
            &archive,
            &projects,
            true,
            stop,
            &mut report,
        )?;
        Ok(report)
    }

    /// Only takes away the transcripts of projects the account no longer sees; copies nothing.
    /// Quick once [`Self::sync`] has seen the transcripts, so a change of folders or sharing
    /// can apply at once and leave the copying to the next synchronization.
    pub fn prepare(
        &mut self,
        paths: &DataPaths,
        id: Uuid,
        projects: &[Project],
    ) -> io::Result<HostSessionSyncReport> {
        let (current, archive, projects) = open(paths, id, projects)?;
        let mut report = HostSessionSyncReport::default();
        self.revoke(&current, &archive, &projects, None, &mut report)?;
        Ok(report)
    }

    pub fn withdraw(&mut self, paths: &DataPaths, id: Uuid) -> io::Result<()> {
        let root_path = paths.instances.join(id.to_string()).join(ROOT);
        if !root_path.exists() {
            return Ok(());
        }
        let root = Directory::open(&root_path)?;
        let current = root.child(CURRENT, true)?;
        let archive = root.child("archive", true)?;
        for name in current.entries()? {
            current.archive(&name, &archive)?;
        }
        self.stamps.clear();
        self.titles.clear();
        self.over_limit.clear();
        Ok(())
    }

    fn revoke(
        &mut self,
        current: &Directory,
        archive: &Directory,
        projects: &[Project],
        stop: Option<&AtomicBool>,
        report: &mut HostSessionSyncReport,
    ) -> io::Result<()> {
        for name in current.entries()? {
            let mut recognized = false;
            if let Ok(folder) = current.child(&name, false) {
                for file_name in folder
                    .entries()?
                    .into_iter()
                    .filter(|name| session_id(name).is_some())
                {
                    if let Some(stop) = stop {
                        interrupted(stop)?;
                    }
                    let permitted = (|| -> io::Result<()> {
                        let id = session_id(&file_name).expect("validated session name");
                        let file = folder.open_file(&file_name, false)?;
                        // An unchanged transcript keeps its first directory, so only the
                        // projects it is checked against can have changed.
                        if let Some(cached) = self.stamps.get(&folder.path.join(&file_name))
                            && stamp_file(&file).is_ok_and(|stamp| cached.source == stamp)
                        {
                            return if cached.scope == projects
                                || records::authorized(&cached.cwd, projects)
                            {
                                Ok(())
                            } else {
                                Err(records::rejected(records::Rejection::Scope))
                            };
                        }
                        let session = records::scan(&file, id, projects, true, false, true)?
                            .ok_or_else(|| records::rejected(records::Rejection::Invalid))?;
                        if crate::guest_path::guest_path(&session.cwd)
                            .is_some_and(|path| records::project_key(&path) == name)
                        {
                            Ok(())
                        } else {
                            Err(records::rejected(records::Rejection::Scope))
                        }
                    })();
                    if permitted.is_ok() {
                        recognized = true;
                    } else {
                        folder.archive(&file_name, archive)?;
                        if let Some(id) = session_id(&file_name) {
                            match folder.archive(id, archive) {
                                Ok(()) => {}
                                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                                Err(error) => return Err(error),
                            }
                        }
                        self.stamps.remove(&folder.path.join(&file_name));
                        report.reject(&permitted.expect_err("rejected transcript"));
                    }
                }
            }
            if !recognized {
                current.archive(&name, archive)?;
                self.stamps
                    .retain(|path, _| !path.starts_with(current.path.join(&name)));
                self.titles
                    .retain(|path, _| !path.starts_with(current.path.join(&name)));
            }
        }
        Ok(())
    }
}

/// The account's transcript folders, and the projects among `projects` still in place.
fn open(
    paths: &DataPaths,
    id: Uuid,
    projects: &[Project],
) -> io::Result<(Directory, Directory, Vec<Project>)> {
    let root_path = paths.instances.join(id.to_string()).join(ROOT);
    cm_platform::create_private_dir(&root_path).map_err(io::Error::other)?;
    let root = Directory::open(&root_path)?;
    let current = root.child(CURRENT, true)?;
    let archive = root.child("archive", true)?;
    let projects = projects
        .iter()
        .filter(|project| {
            cm_platform::inspect_folder(&project.path).is_ok_and(|found| {
                Path::new(&found.path) == project.path
                    && found.identity.file_id == project.identity.file_id
                    && (project.identity.birth_ns == 0
                        || found.identity.birth_ns == project.identity.birth_ns)
            })
        })
        .cloned()
        .collect();
    Ok((current, archive, projects))
}

/// Accounts take turns copying to and from this computer's transcripts.
fn exclusive(stop: &AtomicBool) -> io::Result<MutexGuard<'static, ()>> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let lock = LOCK.get_or_init(|| Mutex::new(()));
    loop {
        match lock.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(_)) => {
                return Err(io::Error::other("session synchronization lock poisoned"));
            }
            Err(TryLockError::WouldBlock) => {
                interrupted(stop)?;
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

fn interrupted(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(io::ErrorKind::Interrupted.into())
    } else {
        Ok(())
    }
}

fn stamp_file(file: &std::fs::File) -> io::Result<Stamp> {
    let metadata = file.metadata()?;
    Ok(Stamp {
        identity: cm_platform::file_identity(file)?,
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}
fn stamp_path(path: &Path) -> io::Result<Stamp> {
    stamp_file(&cm_platform::open_without_links(path)?)
}
fn session_id(name: &str) -> Option<&str> {
    let id = name.strip_suffix(".jsonl")?;
    let parsed = Uuid::parse_str(id).ok()?;
    (parsed.to_string() == id).then_some(id)
}

pub(crate) fn session_files(path: &Path) -> io::Result<Vec<cm_guest::mounts::SessionFile>> {
    let current = Directory::open(path)?;
    let mut files = Vec::new();
    for project in current.entries()? {
        if project.is_empty()
            || project.len() > 220
            || !project
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            continue;
        }
        let Ok(directory) = current.child(&project, false) else {
            continue;
        };
        for name in directory.entries()? {
            let Some(id) = session_id(&name) else {
                continue;
            };
            if directory.open_file(&name, false).is_err() {
                continue;
            }
            files.push(cm_guest::mounts::SessionFile {
                project: project.clone(),
                name: name.clone(),
            });
            if let Ok(title_dir) = directory.child(id, false)
                && titles::read(&title_dir).is_ok_and(|title| title.is_some())
            {
                files.push(cm_guest::mounts::SessionFile {
                    project: project.clone(),
                    name: format!("{id}/custom-title.json"),
                });
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
