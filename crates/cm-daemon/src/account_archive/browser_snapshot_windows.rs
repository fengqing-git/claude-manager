use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use sha2::Digest;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::super::error::{ArchiveError, Result, require, unchanged};
use super::super::files::{self, Budget, Identity};
use super::super::format::{BLOCK, Entry, MAX_ENTRIES};
use super::paths;

const NO_LINKS: u32 = 0x00200000;
const DIRECTORY: u32 = 0x02000000;

pub(in crate::account_archive) struct Snapshot {
    source: PathBuf,
    destination: PathBuf,
    original: Tree,
    _source_pins: Vec<File>,
    destination_pins: Mutex<Vec<File>>,
    // Last, because a folder cannot be removed until the pins above have closed.
    _folder: Option<tempfile::TempDir>,
}

impl Snapshot {
    pub fn path(&self) -> &Path {
        &self.destination
    }

    /// Removes the folder holding this copy once the copy is finished with.
    pub fn removing(mut self, folder: tempfile::TempDir) -> Self {
        self._folder = Some(folder);
        self
    }

    pub fn verify_source(&self, token: &CancellationToken) -> Result<()> {
        let (tree, _pins) = walk(&self.source, None, token)?;
        unchanged(
            tree == self.original,
            "source browser profile changed during export",
        )
    }

    pub fn scan(&self, token: &CancellationToken) -> Result<Vec<Entry>> {
        self.verify_source(token)?;
        let (mut tree, pins) = walk(&self.destination, None, token)?;
        self.destination_pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(pins);
        for entry in &mut tree.entries {
            if let Some(source) = &mut entry.source {
                source.override_path = Some(
                    self.destination.join(
                        entry
                            .path
                            .strip_prefix("browser/")
                            .ok_or(ArchiveError::Invalid("invalid browser file path"))?,
                    ),
                );
            }
        }
        Ok(tree.entries)
    }

    pub fn open(&self, path: &str) -> Result<File> {
        let (parent, name) = extraction_parent(
            &self.destination,
            path.strip_prefix("browser/")
                .ok_or(ArchiveError::Invalid("invalid browser file path"))?,
            false,
        )?;
        let result = open_file(&name)?;
        self.destination_pins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(parent);
        Ok(result)
    }
}

pub(in crate::account_archive) fn copy(
    source: &Path,
    destination: &Path,
    token: &CancellationToken,
) -> Result<Snapshot> {
    files::cancelled(token)?;
    files::directory(source)?;
    let source = fs::canonicalize(source)?;
    let mut source_pins = pin_ancestors(&source)?;
    let parent = destination
        .parent()
        .ok_or(ArchiveError::Invalid("missing browser snapshot parent"))?;
    files::directory(parent)?;
    let parent = fs::canonicalize(parent)?;
    require(
        !parent.starts_with(&source),
        "browser snapshot is inside the source profile",
    )?;
    let name = destination
        .file_name()
        .ok_or(ArchiveError::Invalid("missing browser snapshot name"))?;
    let destination = parent.join(name);
    let mut destination_pins = pin_ancestors(&parent)?;
    cm_platform::create_private_dir_new(&destination)?;
    destination_pins.push(open_directory(&destination, true)?);
    let (original, pins) = walk(&source, Some(&destination), token)?;
    source_pins.extend(pins);
    let snapshot = Snapshot {
        source,
        destination,
        original,
        _source_pins: source_pins,
        destination_pins: Mutex::new(destination_pins),
        _folder: None,
    };
    snapshot.verify_source(token)?;
    Ok(snapshot)
}

#[derive(Debug, PartialEq, Eq)]
struct DirectoryStamp {
    path: String,
    identity: Identity,
    created: u64,
    modified: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct Tree {
    entries: Vec<Entry>,
    directories: Vec<DirectoryStamp>,
}

fn walk(
    source: &Path,
    destination: Option<&Path>,
    token: &CancellationToken,
) -> Result<(Tree, Vec<File>)> {
    let mut tree = Tree {
        entries: Vec::new(),
        directories: Vec::new(),
    };
    let mut pins = Vec::new();
    visit(
        source,
        destination,
        "browser",
        &mut tree,
        &mut pins,
        &mut Budget::default(),
        token,
    )?;
    tree.entries.sort_by(|a, b| a.path.cmp(&b.path));
    tree.directories.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((tree, pins))
}

fn visit(
    source: &Path,
    destination: Option<&Path>,
    relative: &str,
    tree: &mut Tree,
    pins: &mut Vec<File>,
    budget: &mut Budget,
    token: &CancellationToken,
) -> Result<()> {
    files::cancelled(token)?;
    let directory = open_directory(source, true)?;
    let stamp = directory_stamp(&directory, relative)?;
    if let Some(root) = tree.directories.first() {
        require(
            stamp.identity.device == root.identity.device,
            "browser profile crosses a filesystem boundary",
        )?;
    }
    require(
        tree.entries.len() < MAX_ENTRIES,
        "too many browser profile entries",
    )?;
    tree.entries.push(Entry {
        path: relative.into(),
        directory: true,
        executable: false,
        size: 0,
        content_hash: String::new(),
        extents: Vec::new(),
        source: None,
    });
    let mut names = Vec::new();
    for entry in fs::read_dir(source)? {
        files::cancelled(token)?;
        require(
            names.len() < MAX_ENTRIES,
            "too many browser directory entries",
        )?;
        names.push(entry?.file_name());
    }
    names.sort();
    for name in names {
        files::cancelled(token)?;
        let text = name
            .to_str()
            .ok_or(ArchiveError::Invalid("non Unicode browser file name"))?;
        let relative = format!("{relative}/{text}");
        require(paths::safe(&relative), "unsafe browser profile path")?;
        if paths::excluded(&relative) {
            continue;
        }
        require(
            tree.entries.len() < MAX_ENTRIES,
            "too many browser profile entries",
        )?;
        let path = source.join(&name);
        let before = fs::symlink_metadata(&path)?;
        require(
            !cm_platform::is_reparse(&before),
            "reparse browser profile entry",
        )?;
        if before.is_dir() {
            let child = open_directory(&path, true)?;
            require(
                files::identity(&child)?.device == stamp.identity.device,
                "browser profile crosses a filesystem boundary",
            )?;
            let target = destination.map(|parent| parent.join(&name));
            if let Some(target) = &target {
                cm_platform::create_private_dir_new(target)?;
            }
            visit(
                &path,
                target.as_deref(),
                &relative,
                tree,
                pins,
                budget,
                token,
            )?;
            drop(child);
        } else {
            let file = open_file(&path)?;
            require(
                files::identity(&file)?.device == stamp.identity.device,
                "browser profile crosses a filesystem boundary",
            )?;
            let entry = files::scan_checked_file(
                file.try_clone()?,
                relative,
                budget,
                token,
                &super::super::progress::Progress::silent(),
            )?;
            if let Some(parent) = destination {
                let mut target = create_file(&parent.join(&name), entry.executable)?;
                copy_contents(file, &mut target, &entry, token)?;
            }
            tree.entries.push(entry);
        }
    }
    unchanged(
        directory_stamp(&directory, &stamp.path)? == stamp,
        "browser directory changed during snapshot",
    )?;
    tree.directories.push(stamp);
    pins.push(directory);
    Ok(())
}

fn copy_contents(
    mut source: File,
    target: &mut File,
    entry: &Entry,
    token: &CancellationToken,
) -> Result<()> {
    files::prepare_sparse(target)?;
    target.set_len(entry.size)?;
    let mut bytes = Zeroizing::new(vec![0_u8; BLOCK]);
    let mut digest = files::digest(entry.size);
    for extent in &entry.extents {
        files::cancelled(token)?;
        let block = &mut bytes[..extent.length as usize];
        source.seek(SeekFrom::Start(extent.offset))?;
        source.read_exact(block)?;
        target.seek(SeekFrom::Start(extent.offset))?;
        target.write_all(block)?;
        files::add_extent(&mut digest, extent, block);
    }
    let guard = entry
        .source
        .as_ref()
        .ok_or(ArchiveError::Invalid("missing browser source snapshot"))?;
    unchanged(
        files::hex(&digest.finalize()) == entry.content_hash
            && files::identity(&source)? == guard.identity
            && source.metadata()?.len() == entry.size
            && source.metadata()?.modified()? == guard.modified,
        "browser file changed while copying",
    )?;
    target.set_times(std::fs::FileTimes::new().set_modified(guard.modified))?;
    target.sync_all()?;
    Ok(())
}

fn directory_stamp(file: &File, path: &str) -> Result<DirectoryStamp> {
    let metadata = file.metadata()?;
    Ok(DirectoryStamp {
        path: path.into(),
        identity: files::identity(file)?,
        created: metadata.creation_time(),
        modified: metadata.last_write_time(),
    })
}

fn open_directory(path: &Path, owned: bool) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(NO_LINKS | DIRECTORY)
        .open(path)?;
    let metadata = file.metadata()?;
    require(
        metadata.is_dir() && !cm_platform::is_reparse(&metadata),
        "unsafe browser directory",
    )?;
    if owned {
        cm_platform::check_browser_profile_file(&file)?;
    }
    Ok(file)
}

fn open_file(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(NO_LINKS)
        .open(path)?;
    let metadata = file.metadata()?;
    require(
        metadata.is_file()
            && !cm_platform::is_reparse(&metadata)
            && cm_platform::file_link_count(&file)? == 1,
        "unsafe browser file or hard link",
    )?;
    cm_platform::check_browser_profile_file(&file)?;
    Ok(file)
}

fn create_file(path: &Path, executable: bool) -> Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(1)
        .custom_flags(NO_LINKS)
        .open(path)?;
    cm_platform::protect_private_file(path, &file)?;
    cm_platform::check_private_file(&file)?;
    files::mode(&file, executable)?;
    Ok(file)
}

fn pin_ancestors(path: &Path) -> Result<Vec<File>> {
    let mut paths = path
        .ancestors()
        .filter(|path| path.is_absolute())
        .collect::<Vec<_>>();
    paths.reverse();
    paths
        .into_iter()
        .map(|path| open_directory(path, false))
        .collect()
}

fn extraction_parent(
    root: &Path,
    relative: &str,
    has_browser: bool,
) -> Result<(Vec<File>, PathBuf)> {
    let validation = if has_browser {
        relative.to_owned()
    } else {
        format!("browser/{relative}")
    };
    require(
        paths::persistent(&validation),
        "invalid browser extraction path",
    )?;
    let mut pins = pin_ancestors(root)?;
    let mut path = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_none() {
            return Ok((pins, path));
        }
        pins.push(open_directory(&path, true)?);
    }
    Err(ArchiveError::Invalid("missing browser extraction name"))
}

pub(in crate::account_archive) fn make_directory(root: &Path, relative: &str) -> Result<()> {
    let (_pins, path) = extraction_parent(root, relative, true)?;
    cm_platform::create_private_dir_new(&path)?;
    cm_platform::check_private_directory(&path)?;
    Ok(())
}

pub(in crate::account_archive) fn fresh(
    root: &Path,
    relative: &str,
    executable: bool,
) -> Result<File> {
    let (_pins, path) = extraction_parent(root, relative, true)?;
    create_file(&path, executable)
}

#[cfg(test)]
#[path = "browser_snapshot_windows_tests.rs"]
mod tests;
