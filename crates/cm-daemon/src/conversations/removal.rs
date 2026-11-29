//! Removing one conversation's files on this computer (`docs/conversation-sync.md`): its record
//! and its folder (subagents, tool output, title) wherever the account's conversation view
//! keeps them — the conversation library, in project folders the account may see, and the
//! account's own conversations — and the copies the old per-file sync archived of it. Only
//! entries named after the session id are touched, never a project folder, and nothing is
//! followed through a link. Blocking.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cm_conversations::{Rules, transcript_cwd};
use cm_instance::ConversationLayout;

use super::directory::open_record;
use super::is_session;

/// Entries read from each side of the view.
const MAX_FOLDERS: usize = 10_000;
const RECORD_BYTES_READ: u64 = 64 * 1024;

/// Where one account's conversations can be on this computer.
pub(super) struct HostPlaces {
    /// The view while Linux has it mounted; without it the library is left alone.
    pub(super) layout: Option<ConversationLayout>,
    /// The account's folder of copies the old per-file sync kept.
    pub(super) archive: PathBuf,
}

/// Removes the conversation's files and says how many entries went. Its records go last, once
/// everything else went: a failure leaves the conversation listed, and deleting it again
/// finishes.
pub(super) fn remove(places: &HostPlaces, session: &str) -> io::Result<u32> {
    if !is_session(session) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a conversation id",
        ));
    }
    let mut projects = Vec::new();
    if let Some(layout) = &places.layout {
        projects.extend(own_projects(&layout.private)?);
        for (project, folder) in library_projects(&layout.library, &layout.rules)? {
            if belongs(&project, session, &layout.rules, folder) {
                projects.push(project);
            }
        }
    }
    let mut removed = 0;
    for project in &projects {
        removed += remove_entry(&project.join(session))?;
    }
    for side in ["host", "vm"] {
        removed += remove_entry(
            &places
                .archive
                .join(format!("conflict-{side}-{session}.jsonl")),
        )?;
    }
    for project in &projects {
        removed += remove_entry(&project.join(format!("{session}.jsonl")))?;
    }
    Ok(removed)
}

/// The account's own project folders.
fn own_projects(private: &Path) -> io::Result<Vec<PathBuf>> {
    folders(private).map(|found| found.into_iter().map(|(path, _)| path).collect())
}

/// The library's project folders the view could show this account, with their shared folder.
fn library_projects(library: &Path, rules: &Rules) -> io::Result<Vec<(PathBuf, usize)>> {
    Ok(folders(library)?
        .into_iter()
        .filter_map(|(path, name)| {
            let (_, folder) = rules.shown_name(&name)?;
            Some((path, folder))
        })
        .collect())
}

/// Real folders in `parent`, never links; none when it does not exist.
fn folders(parent: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(entries
        .take(MAX_FOLDERS)
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.path(), entry.file_name().into_string().ok()?)))
        .collect())
}

/// Whether the library's copy of the conversation is one the account sees: it started inside
/// the shared folder, as the view checks. A record that names no folder, or none at all (only
/// its folder is left), goes by the project folder's name.
fn belongs(project: &Path, session: &str, rules: &Rules, folder: usize) -> bool {
    let Some(record) = open_record(&project.join(format!("{session}.jsonl"))) else {
        return true;
    };
    transcript_cwd(record, RECORD_BYTES_READ).is_none_or(|cwd| rules.belongs(folder, &cwd))
}

/// 1 when something was removed, 0 when nothing was there. A link goes, not what it names.
fn remove_entry(path: &Path) -> io::Result<u32> {
    let kind = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata.file_type(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    if kind.is_dir() {
        fs::remove_dir_all(path)?;
    } else if let Err(error) = fs::remove_file(path) {
        // Windows removes a link to a folder as a folder.
        if !(cfg!(windows) && kind.is_symlink()) {
            return Err(error);
        }
        fs::remove_dir(path)?;
    }
    Ok(1)
}

#[cfg(test)]
#[path = "removal_tests.rs"]
mod tests;
