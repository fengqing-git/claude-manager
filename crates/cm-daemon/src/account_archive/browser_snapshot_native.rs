use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use nix::dir::Dir;
use nix::fcntl::{OFlag, open as open_path, openat};
use nix::sys::stat::{Mode, fstatat, mkdirat};
use sha2::Digest;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::super::error::{ArchiveError, Result, require, unchanged};
use super::super::files::{self, Budget, Identity};
use super::super::format::{BLOCK, Entry, MAX_ENTRIES};
use super::paths;

const READ: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_CLOEXEC)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_NONBLOCK);

pub(in crate::account_archive) struct Snapshot {
    source_path: PathBuf,
    source: File,
    destination_path: PathBuf,
    destination: File,
    original: Tree,
}

impl Snapshot {
    pub fn path(&self) -> &Path {
        &self.destination_path
    }

    pub fn verify_source(&self, token: &CancellationToken) -> Result<()> {
        verify_root(&self.source_path, &self.source)?;
        let current = walk(&self.source, None, token)?;
        unchanged(
            current == self.original,
            "source browser profile changed during export",
        )?;
        verify_root(&self.source_path, &self.source)
    }

    pub fn scan(&self, token: &CancellationToken) -> Result<Vec<Entry>> {
        self.verify_source(token)?;
        verify_root(&self.destination_path, &self.destination)?;
        let mut entries = walk(&self.destination, None, token)?.entries;
        for entry in &mut entries {
            if let Some(source) = &mut entry.source {
                source.override_path = Some(
                    self.destination_path.join(
                        entry
                            .path
                            .strip_prefix("browser/")
                            .ok_or(ArchiveError::Invalid("invalid browser file path"))?,
                    ),
                );
            }
        }
        Ok(entries)
    }

    pub fn open(&self, path: &str) -> Result<File> {
        require(paths::persistent(path), "invalid browser source path")?;
        verify_root(&self.destination_path, &self.destination)?;
        let relative = path
            .strip_prefix("browser/")
            .ok_or(ArchiveError::Invalid("invalid browser file path"))?;
        let mut parts = relative.split('/').peekable();
        let mut parent = self.destination.try_clone()?;
        while let Some(part) = parts.next() {
            let file = child(&parent, OsStr::new(part))?;
            if parts.peek().is_none() {
                check_file(&file)?;
                return Ok(file);
            }
            check_directory(&file)?;
            parent = file;
        }
        Err(ArchiveError::Invalid("missing browser source file"))
    }
}

pub(in crate::account_archive) fn copy(
    source: &Path,
    destination: &Path,
    token: &CancellationToken,
) -> Result<Snapshot> {
    files::cancelled(token)?;
    files::directory(source)?;
    let source_path = fs::canonicalize(source)?;
    let source_file = directory(&source_path)?;
    let parent_path = destination
        .parent()
        .ok_or(ArchiveError::Invalid("missing browser snapshot parent"))?;
    files::directory(parent_path)?;
    let parent_path = fs::canonicalize(parent_path)?;
    require(
        !parent_path.starts_with(&source_path),
        "browser snapshot is inside the source profile",
    )?;
    let parent = directory(&parent_path)?;
    let name = destination
        .file_name()
        .ok_or(ArchiveError::Invalid("missing browser snapshot name"))?;
    let destination_file = create_directory(&parent, name)?;
    let destination_path = parent_path.join(name);
    let original = walk(&source_file, Some(&destination_file), token)?;
    let snapshot = Snapshot {
        source_path,
        source: source_file,
        destination_path,
        destination: destination_file,
        original,
    };
    snapshot.verify_source(token)?;
    Ok(snapshot)
}

#[derive(Debug, PartialEq, Eq)]
struct DirectoryStamp {
    path: String,
    identity: Identity,
    modified: std::time::SystemTime,
    changed: (i64, i64),
}

#[derive(Debug, PartialEq, Eq)]
struct Tree {
    entries: Vec<Entry>,
    directories: Vec<DirectoryStamp>,
}

fn walk(source: &File, destination: Option<&File>, token: &CancellationToken) -> Result<Tree> {
    let mut tree = Tree {
        entries: Vec::new(),
        directories: Vec::new(),
    };
    visit(
        source,
        destination,
        "browser",
        &mut tree,
        &mut Budget::default(),
        token,
    )?;
    tree.entries.sort_by(|a, b| a.path.cmp(&b.path));
    tree.directories.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(tree)
}

fn visit(
    source: &File,
    destination: Option<&File>,
    relative: &str,
    tree: &mut Tree,
    budget: &mut Budget,
    token: &CancellationToken,
) -> Result<()> {
    files::cancelled(token)?;
    check_directory(source)?;
    let stamp = directory_stamp(source, relative)?;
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
    let mut directory = Dir::openat(
        source,
        OsStr::new("."),
        READ | OFlag::O_DIRECTORY,
        Mode::empty(),
    )
    .map_err(std::io::Error::from)?;
    let mut names = Vec::new();
    for entry in directory.iter() {
        files::cancelled(token)?;
        let entry = entry.map_err(std::io::Error::from)?;
        let bytes = entry.file_name().to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        require(
            names.len() < MAX_ENTRIES,
            "too many browser directory entries",
        )?;
        names.push(OsString::from_vec(bytes.to_vec()));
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
        let file = child(source, &name)?;
        let metadata = file.metadata()?;
        require(
            metadata.dev() == stamp.identity.device,
            "browser profile crosses a filesystem boundary",
        )?;
        if metadata.is_dir() {
            let target = destination
                .map(|parent| create_directory(parent, &name))
                .transpose()?;
            visit(&file, target.as_ref(), &relative, tree, budget, token)?;
        } else {
            check_file(&file)?;
            let entry = files::scan_open_file(
                file.try_clone()?,
                relative,
                budget,
                token,
                &super::super::progress::Progress::silent(),
            )?;
            if let Some(parent) = destination {
                let mut target = create_file(parent, &name, entry.executable)?;
                copy_contents(file, &mut target, &entry, token)?;
            }
            tree.entries.push(entry);
        }
    }
    unchanged(
        directory_stamp(source, &stamp.path)? == stamp,
        "browser directory changed during snapshot",
    )?;
    tree.directories.push(stamp);
    if let Some(destination) = destination {
        destination.sync_all()?;
    }
    Ok(())
}

fn copy_contents(
    mut source: File,
    target: &mut File,
    entry: &Entry,
    token: &CancellationToken,
) -> Result<()> {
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
        modified: metadata.modified()?,
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    })
}

fn directory(path: &Path) -> Result<File> {
    let file = File::from(
        open_path(path, READ | OFlag::O_DIRECTORY, Mode::empty()).map_err(std::io::Error::from)?,
    );
    check_directory(&file)?;
    Ok(file)
}

fn verify_root(path: &Path, retained: &File) -> Result<()> {
    files::directory(path)?;
    require(
        files::identity(&directory(path)?)? == files::identity(retained)?,
        "browser profile root was replaced",
    )
}

fn child(parent: &File, name: &OsStr) -> Result<File> {
    let before = fstatat(parent, name, nix::fcntl::AtFlags::AT_SYMLINK_NOFOLLOW)
        .map_err(std::io::Error::from)?;
    require(
        matches!(before.st_mode & libc::S_IFMT, libc::S_IFDIR | libc::S_IFREG),
        "unsafe browser profile file type",
    )?;
    let file = File::from(openat(parent, name, READ, Mode::empty()).map_err(std::io::Error::from)?);
    let after = file.metadata()?;
    require(
        after.dev() == before.st_dev as u64
            && after.ino() == before.st_ino
            && after.mode() & u32::from(libc::S_IFMT) == u32::from(before.st_mode & libc::S_IFMT),
        "browser profile entry was replaced",
    )?;
    Ok(file)
}

fn check_directory(file: &File) -> Result<()> {
    let metadata = file.metadata()?;
    require(
        metadata.is_dir()
            && metadata.uid() == nix::unistd::geteuid().as_raw()
            && metadata.mode() & 0o022 == 0,
        "unsafe browser directory owner or permissions",
    )
}

fn check_file(file: &File) -> Result<()> {
    let metadata = file.metadata()?;
    require(
        metadata.is_file()
            && metadata.nlink() == 1
            && metadata.uid() == nix::unistd::geteuid().as_raw(),
        "unsafe browser file owner or hard link",
    )
}

fn create_directory(parent: &File, name: &OsStr) -> Result<File> {
    mkdirat(parent, name, Mode::S_IRWXU).map_err(std::io::Error::from)?;
    let file = child(parent, name)?;
    check_directory(&file)?;
    Ok(file)
}

fn create_file(parent: &File, name: &OsStr, executable: bool) -> Result<File> {
    let flags =
        OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW;
    let file = File::from(
        openat(parent, name, flags, Mode::S_IRUSR | Mode::S_IWUSR).map_err(std::io::Error::from)?,
    );
    check_file(&file)?;
    files::mode(&file, executable)?;
    Ok(file)
}

fn extraction_parent(root: &Path, relative: &str) -> Result<(File, OsString)> {
    require(
        paths::persistent(relative),
        "invalid browser extraction path",
    )?;
    let mut file = directory(root)?;
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return Ok((file, OsString::from(part)));
        }
        file = child(&file, OsStr::new(part))?;
        check_directory(&file)?;
    }
    Err(ArchiveError::Invalid("missing browser extraction name"))
}

pub(in crate::account_archive) fn make_directory(root: &Path, relative: &str) -> Result<()> {
    let (parent, name) = extraction_parent(root, relative)?;
    create_directory(&parent, &name).map(|_| ())
}

pub(in crate::account_archive) fn fresh(
    root: &Path,
    relative: &str,
    executable: bool,
) -> Result<File> {
    let (parent, name) = extraction_parent(root, relative)?;
    create_file(&parent, &name, executable)
}
