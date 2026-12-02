//! Updating an installed folder in place, as the Windows setup program does (`docs/release.md`
//! 〈增量更新〉): only that elevated program may write the installation, and the installation is
//! too large to copy whole. Three steps, each a run of its own:
//!
//! - [`stage`], while the installed version still runs: checks every file the patch keeps
//!   (size and SHA-256) and the ones it patches against, then writes each changed file next to
//!   its final place as `<name>.cm-patch-<tag>` and checks it against the manifest. Nothing
//!   installed changes; a failure removes what it wrote.
//! - [`swap`], once nothing from the folder runs: checks the staged files again, moves each
//!   installed one aside as `<name>.cm-old-<tag>` and the staged one in, then moves aside what the
//!   new version lacks, the files named `last` after all others (the programs and signed
//!   inventory that make an installation verifiable, as the full setup program swaps them). Any
//!   failure puts everything back; done, the old files go.
//! - [`discard`]: removes what a stage wrote, when the update stops before the swap.
//!
//! Paths follow the signed Windows inventory's rules; links are never followed or made.

use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use crate::apply::{Entries, check_header, next_entry, open_patch, read_plan, reference};
use crate::codec;
use crate::manifest::{Content, Item, Plan};
use crate::paths::check_windows_path;
use crate::tree::file_sha256;
use crate::{Header, PatchError};

/// The suffix of a staged file, before the tag.
pub const STAGED: &str = ".cm-patch-";
/// The suffix of an installed file moved aside, before the tag; the full setup program names
/// its control files' backups the same way.
pub const OLD: &str = ".cm-old-";
const MAX_TAG: usize = 32;

/// What a stage checked and wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Staged {
    /// Installed files checked as they are.
    pub kept: usize,
    /// Files written under their staged names.
    pub written: usize,
    /// Folders the new version adds, made now.
    pub folders: usize,
}

/// What a swap changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Swapped {
    pub replaced: usize,
    pub removed: usize,
    /// Old files that could not be removed now (in use); Windows removes them at the next
    /// restart when it agreed to.
    pub at_restart: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum SwapError {
    /// The installed files are as they were before the swap.
    #[error("{0}; every file is back as it was")]
    Restored(PatchError),
    /// Some files could not be put back: the installation is part old, part new.
    #[error("{error}; could not put back {left}")]
    Broken { error: PatchError, left: String },
}

/// Checks the installation at `dir` against the patch and writes the changed files beside their
/// places, tagged `tag` (1 to 32 lowercase hexadecimal digits).
pub fn stage(patch: &Path, dir: &Path, expected: &Header, tag: &str) -> Result<Staged, PatchError> {
    check_tag(tag)?;
    check_root(dir)?;
    let mut archive = open_patch(patch)?;
    let mut entries = archive
        .entries()
        .map_err(|error| PatchError::io(patch, error))?;
    let plan = read_plan(&mut entries, patch)?;
    check_header(&plan.header, expected)?;
    check_plan(&plan)?;
    let mut staged = inspect(&plan, dir, tag)?;
    let mut made = Made::default();
    let written = write(&plan, dir, tag, patch, &mut entries, &mut made);
    if let Err(error) = written {
        made.undo();
        return Err(error);
    }
    staged.written = made.files.len();
    staged.folders = made.folders.len();
    Ok(staged)
}

/// Puts the staged files of `tag` in place, `last` (paths of the manifest) after all others.
pub fn swap(
    patch: &Path,
    dir: &Path,
    expected: &Header,
    tag: &str,
    last: &[String],
) -> Result<Swapped, SwapError> {
    let plan = (|| {
        check_tag(tag)?;
        check_root(dir)?;
        let plan = plan_of(patch, expected)?;
        if let Some(path) = last.iter().find(|path| check_windows_path(path).is_err()) {
            return Err(PatchError::Unsupported(path.clone()));
        }
        Ok(plan)
    })()
    .map_err(SwapError::Restored)?;
    let changed = changed(&plan);
    for path in &changed {
        let staged = staged_path(dir, path, tag);
        check_file(&staged, path, plan_file(&plan, path)).map_err(SwapError::Restored)?;
    }
    let mut removed = Vec::new();
    for path in &plan.removed {
        match fs::symlink_metadata(join(dir, path)) {
            Ok(metadata) if metadata.is_file() => removed.push(path.clone()),
            Ok(_) => {
                return Err(SwapError::Restored(PatchError::Unsupported(path.clone())));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(SwapError::Restored(PatchError::io(&join(dir, path), error))),
        }
    }
    let order = moves(&changed, &removed, last);
    let mut journal = Vec::with_capacity(order.len());
    for step in order {
        if let Err(error) = step.apply(dir, tag, &mut journal) {
            let left = undo(dir, tag, journal);
            discard_files(dir, tag, &changed);
            return Err(if left.is_empty() {
                SwapError::Restored(error)
            } else {
                SwapError::Broken {
                    error,
                    left: left.join(", "),
                }
            });
        }
    }
    let mut swapped = Swapped::default();
    for done in &journal {
        match done {
            Done::Replaced { had_old: false, .. } => swapped.replaced += 1,
            Done::Replaced { path, .. } => {
                swapped.replaced += 1;
                remove_old(dir, path, tag, &mut swapped.at_restart);
            }
            Done::Removed { path } => {
                swapped.removed += 1;
                remove_old(dir, path, tag, &mut swapped.at_restart);
            }
        }
    }
    Ok(swapped)
}

/// Removes the files a stage of `tag` wrote; returns how many there were.
pub fn discard(
    patch: &Path,
    dir: &Path,
    expected: &Header,
    tag: &str,
) -> Result<usize, PatchError> {
    check_tag(tag)?;
    check_root(dir)?;
    let plan = plan_of(patch, expected)?;
    Ok(discard_files(dir, tag, &changed(&plan)))
}

fn plan_of(patch: &Path, expected: &Header) -> Result<Plan, PatchError> {
    let mut archive = open_patch(patch)?;
    let mut entries = archive
        .entries()
        .map_err(|error| PatchError::io(patch, error))?;
    let plan = read_plan(&mut entries, patch)?;
    check_header(&plan.header, expected)?;
    check_plan(&plan)?;
    Ok(plan)
}

/// The tag names one attempt's files; the setup program's attempt ids are such digits.
fn check_tag(tag: &str) -> Result<(), PatchError> {
    let is_tag = (1..=MAX_TAG).contains(&tag.len())
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if is_tag {
        Ok(())
    } else {
        Err(PatchError::Malformed(format!("{tag:?} is not a tag")))
    }
}

fn check_root(dir: &Path) -> Result<(), PatchError> {
    let metadata = fs::symlink_metadata(dir).map_err(|error| PatchError::io(dir, error))?;
    if metadata.is_dir() {
        Ok(())
    } else {
        Err(PatchError::Unsupported(dir.display().to_string()))
    }
}

/// Only folders and files, at paths that mean one file on Windows.
fn check_plan(plan: &Plan) -> Result<(), PatchError> {
    let paths = plan.items.iter().map(Item::path);
    for path in paths.chain(plan.removed.iter().map(String::as_str)) {
        check_windows_path(path).map_err(|_| PatchError::Unsupported(path.to_owned()))?;
    }
    match plan
        .items
        .iter()
        .find(|item| matches!(item, Item::Symlink { .. }))
    {
        Some(link) => Err(PatchError::Unsupported(link.path().to_owned())),
        None => Ok(()),
    }
}

/// The files the patch writes, in manifest order.
fn changed(plan: &Plan) -> Vec<String> {
    plan.items
        .iter()
        .filter_map(|item| match item {
            Item::File { path, content, .. } if *content != Content::Unchanged => {
                Some(path.clone())
            }
            _ => None,
        })
        .collect()
}

fn plan_file<'a>(plan: &'a Plan, path: &str) -> &'a Item {
    plan.items
        .iter()
        .find(|item| item.path() == path)
        .unwrap_or_else(|| unreachable!("{path} comes from the plan"))
}

/// `path` below `dir`, one component at a time.
fn join(dir: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(dir.to_path_buf(), |joined, part| joined.join(part))
}

fn tagged(dir: &Path, path: &str, suffix: &str, tag: &str) -> PathBuf {
    let mut joined = join(dir, path).into_os_string();
    joined.push(format!("{suffix}{tag}"));
    PathBuf::from(joined)
}

fn staged_path(dir: &Path, path: &str, tag: &str) -> PathBuf {
    tagged(dir, path, STAGED, tag)
}

fn old_path(dir: &Path, path: &str, tag: &str) -> PathBuf {
    tagged(dir, path, OLD, tag)
}

/// What is installed fits the patch: folders are folders, every kept file has its size and
/// SHA-256, files to patch are there, and nothing is staged yet. Returns the counts so far.
fn inspect(plan: &Plan, dir: &Path, tag: &str) -> Result<Staged, PatchError> {
    let mut staged = Staged::default();
    for item in &plan.items {
        let target = join(dir, item.path());
        let found = match fs::symlink_metadata(&target) {
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(PatchError::io(&target, error)),
        };
        let is_file = found.as_ref().is_some_and(fs::Metadata::is_file);
        match item {
            Item::Dir { path, .. } => {
                if found.as_ref().is_some_and(|metadata| !metadata.is_dir()) {
                    return Err(PatchError::Unsupported(path.clone()));
                }
            }
            Item::File { path, content, .. } => {
                if found.is_some() && !is_file {
                    return Err(PatchError::Unsupported(path.clone()));
                }
                match content {
                    Content::Unchanged => {
                        if !is_file {
                            return Err(PatchError::Missing(path.clone()));
                        }
                        check_file(&target, path, item)?;
                        staged.kept += 1;
                    }
                    Content::Patch(_) if !is_file => {
                        return Err(PatchError::Missing(path.clone()));
                    }
                    Content::Patch(_) | Content::Full(_) => {
                        let staged = staged_path(dir, path, tag);
                        if fs::symlink_metadata(&staged).is_ok() {
                            return Err(PatchError::io(
                                &staged,
                                io::ErrorKind::AlreadyExists.into(),
                            ));
                        }
                    }
                }
            }
            Item::Symlink { path, .. } => return Err(PatchError::Unsupported(path.clone())),
        }
    }
    for path in &plan.removed {
        if let Ok(metadata) = fs::symlink_metadata(join(dir, path))
            && !metadata.is_file()
        {
            return Err(PatchError::Unsupported(path.clone()));
        }
    }
    Ok(staged)
}

/// The file at `file` is the manifest's `item`, byte for byte.
fn check_file(file: &Path, path: &str, item: &Item) -> Result<(), PatchError> {
    let Item::File { size, sha256, .. } = item else {
        return Err(PatchError::Unsupported(path.to_owned()));
    };
    let (digest, length) = file_sha256(file)?;
    let what = if length != *size {
        "size"
    } else if digest != *sha256 {
        "SHA-256"
    } else {
        return Ok(());
    };
    Err(PatchError::Verify {
        path: path.to_owned(),
        what,
    })
}

/// What a stage wrote, so a failure can take it back.
#[derive(Default)]
struct Made {
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

impl Made {
    fn undo(self) {
        for file in self.files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
    }
}

fn write(
    plan: &Plan,
    dir: &Path,
    tag: &str,
    patch: &Path,
    entries: &mut Entries<'_>,
    made: &mut Made,
) -> Result<(), PatchError> {
    for item in &plan.items {
        let target = join(dir, item.path());
        match item {
            Item::Dir { .. } => {
                if fs::symlink_metadata(&target).is_err() {
                    fs::create_dir(&target).map_err(|error| PatchError::io(&target, error))?;
                    made.folders.push(target);
                }
            }
            Item::File {
                path,
                size,
                content: content @ (Content::Patch(blob) | Content::Full(blob)),
                ..
            } => {
                let base = matches!(content, Content::Patch(_))
                    .then(|| reference(&target, path, *size))
                    .transpose()?;
                let entry = next_entry(entries, patch, blob)?;
                let staged = staged_path(dir, path, tag);
                let output = File::options()
                    .write(true)
                    .create_new(true)
                    .open(&staged)
                    .map_err(|error| PatchError::io(&staged, error))?;
                made.files.push(staged.clone());
                codec::decode(entry, base.as_deref(), *size, BufWriter::new(&output)).map_err(
                    |error| PatchError::Blob {
                        path: path.clone(),
                        detail: error.to_string(),
                    },
                )?;
                output
                    .sync_all()
                    .map_err(|error| PatchError::io(&staged, error))?;
                drop(output);
                check_file(&staged, path, item)?;
            }
            Item::File { .. } | Item::Symlink { .. } => {}
        }
    }
    if entries.next().is_some() {
        return Err(PatchError::Malformed(
            "the patch holds more than its manifest names".into(),
        ));
    }
    Ok(())
}

/// The order of a swap: the changed files, then the removed ones, then the changed files named
/// `last`, in that order.
fn moves(changed: &[String], removed: &[String], last: &[String]) -> Vec<Move> {
    let mut order: Vec<Move> = changed
        .iter()
        .filter(|path| !last.contains(path))
        .map(|path| Move::Replace(path.clone()))
        .collect();
    order.extend(removed.iter().map(|path| Move::Remove(path.clone())));
    order.extend(
        last.iter()
            .filter(|path| changed.contains(path))
            .map(|path| Move::Replace(path.clone())),
    );
    order
}

#[derive(Debug, PartialEq, Eq)]
enum Move {
    Replace(String),
    Remove(String),
}

enum Done {
    Replaced { path: String, had_old: bool },
    Removed { path: String },
}

impl Move {
    fn apply(self, dir: &Path, tag: &str, journal: &mut Vec<Done>) -> Result<(), PatchError> {
        match self {
            Self::Replace(path) => {
                let target = join(dir, &path);
                let old = old_path(dir, &path, tag);
                let had_old = fs::symlink_metadata(&target).is_ok();
                if had_old {
                    fs::rename(&target, &old).map_err(|error| PatchError::io(&target, error))?;
                }
                let staged = staged_path(dir, &path, tag);
                if let Err(error) = fs::rename(&staged, &target) {
                    if had_old && fs::rename(&old, &target).is_err() {
                        journal.push(Done::Replaced { path, had_old });
                    }
                    return Err(PatchError::io(&target, error));
                }
                journal.push(Done::Replaced { path, had_old });
            }
            Self::Remove(path) => {
                let target = join(dir, &path);
                fs::rename(&target, old_path(dir, &path, tag))
                    .map_err(|error| PatchError::io(&target, error))?;
                journal.push(Done::Removed { path });
            }
        }
        Ok(())
    }
}

/// Takes back `journal`, newest first; returns the paths that could not be put back.
fn undo(dir: &Path, tag: &str, journal: Vec<Done>) -> Vec<String> {
    let mut left = Vec::new();
    for done in journal.into_iter().rev() {
        let restored = match &done {
            // The old file takes its place back over the new one.
            Done::Replaced {
                path,
                had_old: true,
            }
            | Done::Removed { path } => fs::rename(old_path(dir, path, tag), join(dir, path)),
            Done::Replaced {
                path,
                had_old: false,
            } => fs::remove_file(join(dir, path)),
        };
        if restored.is_err() {
            let (Done::Replaced { path, .. } | Done::Removed { path }) = done;
            left.push(path);
        }
    }
    left
}

fn discard_files(dir: &Path, tag: &str, changed: &[String]) -> usize {
    changed
        .iter()
        .filter(|path| fs::remove_file(staged_path(dir, path, tag)).is_ok())
        .count()
}

fn remove_old(dir: &Path, path: &str, tag: &str, at_restart: &mut Vec<String>) {
    let old = old_path(dir, path, tag);
    if fs::remove_file(&old).is_err() {
        remove_at_restart(&old);
        at_restart.push(format!("{path}{OLD}{tag}"));
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn remove_at_restart(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `wide` is NUL terminated and outlives the call; a null target means delete.
    unsafe { MoveFileExW(wide.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
}

#[cfg(not(windows))]
fn remove_at_restart(_path: &Path) {}

#[cfg(test)]
#[path = "inplace_tests.rs"]
mod tests;
