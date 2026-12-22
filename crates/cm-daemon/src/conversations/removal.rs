//! Removing one conversation's files on this computer (`docs/conversation-sync.md`): its record
//! and its folder (subagents, tool output, title) wherever the account's conversation view
//! keeps them — the conversation library, in project folders the account may see, and the
//! account's own conversations — and the copies of it that are not listed: those the old
//! per-file sync archived, and those kept when the account's own went to the library. Only
//! entries named after the session id are touched, never a project folder, and nothing is
//! followed through a link. Blocking.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cm_conversations::{Judge, Standing, Verdict, transcript_cwd};
use cm_instance::ConversationLayout;

use super::directory::{Directory, open_record};
use super::is_session;
use super::projects::verdict;

/// Entries read from each folder of project folders.
const MAX_FOLDERS: usize = 10_000;
const RECORD_BYTES_READ: u64 = 64 * 1024;

/// Where one account's conversations can be on this computer.
pub(super) struct HostPlaces {
    /// The view while Linux has it mounted; without it the library is left alone and only the
    /// copies below go.
    pub(super) layout: Option<ConversationLayout>,
    /// The account's folder of copies the old per-file sync kept.
    pub(super) archive: PathBuf,
    /// The account's folder of copies kept when conversations of its own went to the library
    /// (`DataPaths::merged_conversations`), in project folders like the originals.
    pub(super) merged: PathBuf,
}

/// Removes the conversation's files and says how many entries went. The records it is listed by
/// go last, once everything else went: a failure leaves the conversation listed, and deleting
/// it again finishes.
pub(super) fn remove(places: &HostPlaces, session: &str) -> io::Result<u32> {
    if !is_session(session) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a conversation id",
        ));
    }
    let mut projects = Vec::new();
    if let Some(layout) = &places.layout {
        projects.extend(account_projects(&layout.private)?);
        let judge = Judge::new(&layout.rules);
        for project in library_projects(layout)? {
            if is_seen(&project, session, &judge) {
                projects.push(project.path);
            }
        }
    }
    let record = format!("{session}.jsonl");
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
    for project in account_projects(&places.merged)? {
        removed += remove_entry(&project.join(session))?;
        removed += remove_entry(&project.join(&record))?;
    }
    for project in &projects {
        removed += remove_entry(&project.join(&record))?;
    }
    Ok(removed)
}

/// Every project folder in a place that is the account's alone.
fn account_projects(place: &Path) -> io::Result<Vec<PathBuf>> {
    folders(place).map(|found| found.into_iter().map(|(path, _)| path).collect())
}

/// One of the library's project folders the view could show the account.
struct Project {
    path: PathBuf,
    /// Its shared folder.
    folder: usize,
    /// The account has a folder of its own by the name this one would be shown under.
    has_own: bool,
}

fn library_projects(layout: &ConversationLayout) -> io::Result<Vec<Project>> {
    Ok(folders(&layout.library)?
        .into_iter()
        .filter_map(|(path, name)| {
            let (shown, folder) = layout.rules.shown_name(&name)?;
            let own = fs::symlink_metadata(layout.private.join(shown));
            Some(Project {
                path,
                folder,
                has_own: !matches!(own, Err(error) if error.kind() == io::ErrorKind::NotFound),
            })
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
/// its folder is left), goes by the project folder's name. A copy the account's own folder
/// stays instead of (`Verdict::Linked`) is not seen: what it deletes is its own.
fn is_seen(project: &Project, session: &str, judge: &Judge<'_>) -> bool {
    let record = open_record(&project.path.join(format!("{session}.jsonl")));
    let standing = record
        .and_then(|record| transcript_cwd(record, RECORD_BYTES_READ))
        .map(|cwd| judge.standing(project.folder, &cwd));
    match standing {
        None | Some(Standing::Inside) => !project.has_own || !is_linked(project, judge),
        Some(Standing::Linked(_)) => !project.has_own,
        Some(Standing::Outside | Standing::Unresolved) => false,
    }
}

fn is_linked(project: &Project, judge: &Judge<'_>) -> bool {
    Directory::open(&project.path)
        .ok()
        .and_then(|folder| verdict(&folder, judge, project.folder))
        == Some(Verdict::Linked)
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
