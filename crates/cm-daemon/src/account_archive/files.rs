use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use cm_instance::InstanceDir;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::error::{ArchiveError, Context, Result, Role, require, unchanged};
use super::format::{
    BLOCK, Entry, Extent, MAX_ENTRIES, MAX_EXTENTS, MAX_LOGICAL, MAX_STORED, SourceGuard,
    persistent, safe_relative,
};
use super::progress::Progress;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Identity {
    pub device: u64,
    pub inode: u64,
}

pub(super) fn identity(file: &File) -> Result<Identity> {
    platform::identity(file).map_err(Into::into)
}

pub(super) fn directory_identity(path: &Path) -> Result<Identity> {
    directory(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    platform::protect(&mut options);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000 | 0x02000000);
    }
    identity(&options.open(path)?)
}

pub(super) fn make_directory(path: &Path) -> Result<()> {
    let parent = path
        .parent()
        .ok_or(ArchiveError::Invalid("missing directory parent"))?;
    directory(parent)?;
    #[cfg(windows)]
    {
        cm_platform::create_private_dir(path)?;
        cm_platform::check_private_directory(path)?;
        Ok(())
    }
    #[cfg(not(windows))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    #[cfg(not(windows))]
    {
        match builder.create(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        directory(path)
    }
}

pub(super) fn directory(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    require(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "unsafe directory",
    )?;
    platform::check_directory(&metadata)?;
    #[cfg(windows)]
    cm_platform::check_owned_directory(path)?;
    Ok(())
}

/// How long to wait for a program that holds a file only for a moment, such as a virus scan
/// of a file just written or a Linux that has just stopped.
#[cfg(windows)]
const HELD_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Runs `attempt` again for a little while when another program holds the file.
#[cfg(windows)]
pub(super) fn when_released<T>(
    mut attempt: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let started = std::time::Instant::now();
    loop {
        match attempt() {
            Err(error)
                if super::error::may_clear_soon(&error) && started.elapsed() < HELD_LIMIT =>
            {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

#[cfg(not(windows))]
pub(super) fn when_released<T>(
    mut attempt: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    attempt()
}

pub(super) fn open(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    platform::protect(&mut options);
    let file = when_released(|| options.open(path))?;
    let metadata = file.metadata()?;
    require(metadata.is_file(), "not a regular file")?;
    platform::check_file(&file, &metadata)?;
    Ok(file)
}

pub(super) fn fresh(path: &Path, executable: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    platform::protect(&mut options);
    let file = options.open(path)?;
    #[cfg(windows)]
    {
        cm_platform::protect_private_file(path, &file)?;
        cm_platform::check_private_file(&file)?;
    }
    mode(&file, executable)?;
    Ok(file)
}

pub(super) fn mode(file: &File, executable: bool) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(if executable {
            0o700
        } else {
            0o600
        }))?;
    }
    #[cfg(not(unix))]
    let _ = (file, executable);
    Ok(())
}

pub(super) fn cancelled(token: &CancellationToken) -> Result<()> {
    if token.is_cancelled() {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn prepare_sparse(file: &File) -> Result<()> {
    platform::prepare_sparse(file).map_err(Into::into)
}

pub(super) fn digest(size: u64) -> Sha256 {
    let mut hash = Sha256::new();
    hash.update(b"cm-account-sparse-v1\0");
    hash.update(size.to_be_bytes());
    hash
}

pub(super) fn add_extent(hash: &mut Sha256, extent: &Extent, bytes: &[u8]) {
    hash.update(extent.offset.to_be_bytes());
    hash.update(extent.length.to_be_bytes());
    hash.update(bytes);
}

#[cfg(test)]
pub(super) fn scan(root: &Path, token: &CancellationToken) -> Result<Vec<Entry>> {
    scan_with_disk(&root.into(), None, token, &Progress::silent())
}

/// What a copy calls the folder with the Linux disk, wherever that folder is.
const VM: &str = "vm";
/// What a copy calls the Linux disk.
pub(super) const DISK: &str = "vm/disk.img";

/// The folders a copy of an account is made of.
#[derive(Debug, Clone)]
pub(super) struct Source {
    /// The account's own folder, always in the data folder.
    root: PathBuf,
    /// The folder with its Linux disk, which may be on another disk.
    vm: PathBuf,
}

impl Source {
    pub(super) fn of(dir: &InstanceDir) -> Self {
        Self {
            root: dir.root().to_owned(),
            vm: dir.vm(),
        }
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    /// The file a copy calls `name`.
    pub(super) fn file(&self, name: &str) -> PathBuf {
        match name.split_once('/') {
            Some((VM, name)) => self.vm.join(name),
            _ => self.root.join(name),
        }
    }

    fn has_disk_elsewhere(&self) -> bool {
        self.vm != self.root.join(VM)
    }
}

/// An account with everything in one folder.
#[cfg(test)]
impl From<&Path> for Source {
    fn from(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            vm: root.join(VM),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DiskSnapshot {
    pub path: PathBuf,
    identity: Identity,
    modified: std::time::SystemTime,
    size: u64,
    content_hash: String,
    /// Bytes of data in the disk, without the zeros it skips.
    pub stored: u64,
}

pub(super) struct DiskOverride {
    pub path: PathBuf,
    pub original: DiskSnapshot,
}

#[cfg(test)]
pub(super) fn disk_source(root: &Path, token: &CancellationToken) -> Result<Option<DiskSnapshot>> {
    disk_path(&root.into(), token)?
        .map(|path| snapshot(&path, token, &Progress::silent()))
        .transpose()
}

/// The account's Linux disk when it has one, after checking it is the only disk there.
pub(super) fn disk_path(source: &Source, token: &CancellationToken) -> Result<Option<PathBuf>> {
    disk_layout(&source.vm, token).role(Role::LinuxDisk)
}

fn disk_layout(vm: &Path, token: &CancellationToken) -> Result<Option<PathBuf>> {
    match fs::symlink_metadata(vm) {
        Ok(_) => directory(vm)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    for child in fs::read_dir(vm)? {
        cancelled(token)?;
        let name = child?
            .file_name()
            .to_str()
            .ok_or(ArchiveError::Invalid("non Unicode VM file name"))?
            .to_ascii_lowercase();
        let extension = Path::new(&name)
            .extension()
            .and_then(|value| value.to_str());
        require(
            !matches!(
                extension,
                Some("img" | "raw" | "qcow" | "qcow2" | "vmdk" | "vdi" | "vhd" | "vhdx")
            ) || matches!(name.as_str(), "disk.img" | "seed.img"),
            "unsupported Linux disk layout",
        )?;
    }
    require(
        matches!(fs::symlink_metadata(vm.join("disk.raw")), Err(ref error) if error.kind() == std::io::ErrorKind::NotFound),
        "unsupported Linux disk layout",
    )?;
    match fs::symlink_metadata(vm.join("disk.img")) {
        Ok(_) => Ok(Some(vm.join("disk.img"))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Reads and hashes the whole disk, as the baseline it must still match at the end.
pub(super) fn snapshot(
    path: &Path,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<DiskSnapshot> {
    let entry = scan_file(path, DISK.into(), &mut Budget::default(), token, progress)
        .role(Role::LinuxDisk)?;
    let stored = entry
        .extents
        .iter()
        .map(|extent| u64::from(extent.length))
        .sum();
    let source = entry
        .source
        .ok_or(ArchiveError::Invalid("missing disk snapshot"))?;
    Ok(DiskSnapshot {
        path: path.to_owned(),
        identity: source.identity,
        modified: source.modified,
        size: entry.size,
        content_hash: entry.content_hash,
        stored,
    })
}

/// Hashes the whole disk again: it must still be what the export started from.
pub(super) fn verify_disk(
    original: &DiskSnapshot,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<()> {
    unchanged(
        snapshot(&original.path, token, progress)? == *original,
        "source Linux disk changed during export",
    )
}

/// The disk is still the same file, with the same size and modification time.
fn verify_disk_identity(original: &DiskSnapshot) -> Result<()> {
    let file = open(&original.path).role(Role::LinuxDisk)?;
    let metadata = file.metadata().role(Role::LinuxDisk)?;
    unchanged(
        identity(&file).role(Role::LinuxDisk)? == original.identity
            && metadata.len() == original.size
            && metadata.modified().role(Role::LinuxDisk)? == original.modified,
        "source Linux disk changed during export",
    )
}

/// Lists the account's files with their extents and hashes; `disk` stands in for its Linux
/// disk. The original disk is only checked for identity here: its full hash is compared again
/// once the copy is written.
pub(super) fn scan_with_disk(
    source: &Source,
    disk: Option<&DiskOverride>,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<Vec<Entry>> {
    directory(&source.root).role(Role::AccountFiles)?;
    if let Some(disk) = disk {
        require(
            disk.original.path == source.file(DISK)
                && disk.path.is_absolute()
                && disk.path != disk.original.path,
            "invalid Linux disk replacement",
        )?;
        verify_disk_identity(&disk.original)?;
    }
    let mut listing = Listing {
        source,
        disk,
        entries: Vec::new(),
        budget: Budget::default(),
        token,
        progress,
    };
    listing.visit(&source.root, "").role(Role::AccountFiles)?;
    if source.has_disk_elsewhere() {
        listing.visit_elsewhere().role(Role::LinuxDisk)?;
    }
    let mut entries = listing.entries;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    unchanged(
        disk.is_none() || entries.iter().any(|entry| entry.path == DISK),
        "source Linux disk disappeared",
    )?;
    Ok(entries)
}

/// The logical bytes a scan of the account will walk through, for its progress.
pub(super) fn scan_size(source: &Source, disk: Option<&DiskOverride>) -> u64 {
    let small = fs::read_dir(&source.root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|child| child.metadata().ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum::<u64>();
    let disk = disk
        .and_then(|disk| fs::metadata(&disk.path).ok())
        .map_or(0, |metadata| metadata.len());
    small.saturating_add(disk)
}

/// The entries of a copy as its folders are walked.
struct Listing<'a> {
    source: &'a Source,
    disk: Option<&'a DiskOverride>,
    entries: Vec<Entry>,
    budget: Budget,
    token: &'a CancellationToken,
    progress: &'a Progress,
}

impl Listing<'_> {
    /// The folder with the disk under the name a copy gives it. An account that never started
    /// has none.
    fn visit_elsewhere(&mut self) -> Result<()> {
        let vm = &self.source.vm;
        match fs::symlink_metadata(vm) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        self.add_folder(VM.to_owned())?;
        self.visit(vm, VM)
    }

    /// Lists what is in `folder`, which the copy calls `name` (nothing for the account's own).
    fn visit(&mut self, folder: &Path, name: &str) -> Result<()> {
        cancelled(self.token)?;
        directory(folder)?;
        for child in fs::read_dir(folder)? {
            cancelled(self.token)?;
            let child = child?;
            let child_name = child
                .file_name()
                .into_string()
                .map_err(|_| ArchiveError::Invalid("non Unicode file name"))?;
            let child_name = if name.is_empty() {
                child_name
            } else {
                format!("{name}/{child_name}")
            };
            require(safe_relative(&child_name), "unsafe source path")?;
            // Left behind where the disk used to be; the copy takes the one in use.
            let is_old_disk = child_name == VM && self.source.has_disk_elsewhere();
            if persistent(&child_name) && !is_old_disk {
                self.add(&child.path(), child_name)?;
            }
        }
        Ok(())
    }

    fn add(&mut self, path: &Path, name: String) -> Result<()> {
        require(
            self.disk.is_none() || name != "vm/disk.raw",
            "unsupported Linux disk layout",
        )?;
        let metadata = fs::symlink_metadata(path)?;
        require(
            !metadata.file_type().is_symlink(),
            "symbolic links cannot be archived",
        )?;
        if metadata.is_dir() {
            require(name != DISK, "Linux disk must be a regular file")?;
            self.add_folder(name.clone())?;
            return self.visit(path, &name);
        }
        require(self.entries.len() < MAX_ENTRIES, "too many files")?;
        let replacement = self.disk.filter(|_| name == DISK);
        let source_path = replacement.map_or(path, |disk| disk.path.as_path());
        let role = if replacement.is_some() {
            Role::LinuxDisk
        } else {
            Role::AccountFiles
        };
        let mut entry = scan_file(
            source_path,
            name,
            &mut self.budget,
            self.token,
            self.progress,
        )
        .role(role)?;
        if let Some(disk) = replacement {
            let source = entry
                .source
                .as_mut()
                .ok_or(ArchiveError::Invalid("missing disk source"))?;
            source.override_path = Some(disk.path.clone());
            source.original_disk = Some(disk.original.clone());
        }
        self.entries.push(entry);
        Ok(())
    }

    fn add_folder(&mut self, name: String) -> Result<()> {
        require(self.entries.len() < MAX_ENTRIES, "too many files")?;
        self.entries.push(Entry {
            path: name,
            directory: true,
            executable: false,
            size: 0,
            content_hash: String::new(),
            extents: Vec::new(),
            source: None,
        });
        Ok(())
    }
}

fn scan_file(
    path: &Path,
    name: String,
    budget: &mut Budget,
    token: &CancellationToken,
    progress: &Progress,
) -> Result<Entry> {
    let metadata = fs::symlink_metadata(path)?;
    require(
        !metadata.file_type().is_symlink(),
        "symbolic links cannot be archived",
    )?;
    scan_open_file(open(path)?, name, budget, token, progress)
}

pub(super) fn rename_exclusive(source: &Path, target: &Path) -> Result<()> {
    platform::rename_exclusive(source, target).map_err(Into::into)
}
pub(super) fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[path = "files_scan.rs"]
mod scan;
pub(super) use scan::{Budget, scan_open_file};

#[path = "file_platform.rs"]
mod platform;

#[cfg(all(test, windows))]
mod windows_security_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn moving_a_folder_waits_for_another_reader_of_its_files() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir().expect("temporary root");
        let source = root.path().join("source");
        std::fs::create_dir(&source).expect("source folder");
        let file = source.join("disk.img");
        std::fs::write(&file, b"content").expect("source file");
        let reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .expect("a reader that does not allow deletion");
        let target = root.path().join("target");
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            drop(reader);
        });
        let started = std::time::Instant::now();
        rename_exclusive(&source, &target).expect("the move finishes after the reader leaves");
        release.join().expect("the reader closes");
        assert!(started.elapsed() >= std::time::Duration::from_secs(1));
        assert!(target.join("disk.img").is_file());
    }

    #[test]
    fn plaintext_stage_directories_and_files_have_protected_private_acls() {
        let root = tempfile::tempdir().expect("temporary root");
        let stage = root.path().join("stage");
        make_directory(&stage).expect("private stage");
        cm_platform::check_private_directory(&stage).expect("protected directory");
        let path = stage.join("credentials");
        let mut file = fresh(&path, false).expect("private file");
        cm_platform::check_private_file(&file).expect("protected before writing plaintext");
        file.write_all(b"test-only secret").expect("write fixture");
        drop(file);
        cm_platform::check_private_file(&open(&path).expect("open owned file"))
            .expect("protected after reopening");
    }
}
