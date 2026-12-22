//! Folders of this computer reached through open handles and never through a link: Linux writes
//! in both sides of the conversation view, so what a path leads to can change at any time.
//! Windows has no such handles in std; there each step looks at the path again and refuses links.
//! Blocking.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cm_conversations::{Source, Stamp, is_protected};
#[cfg(unix)]
use nix::fcntl::{AtFlags, OFlag};
#[cfg(unix)]
use nix::sys::stat::Mode;
use uuid::Uuid;

use super::record::{CHUNK, read_range};

/// Entries read of one folder.
const MAX_ENTRIES: usize = 200_000;
/// What a file is called until it is whole: between these, when it was begun and a name of its
/// own.
const PART: (&str, &str) = (".cm-", ".part");
/// How long after that nobody goes on with it any more, in seconds.
const BROKEN_OFF: u64 = 3600;
/// How often something that somebody has open is tried, and the pause between.
const TRIES: u32 = 5;
const TRY_PAUSE: Duration = Duration::from_millis(400);

#[cfg(unix)]
const LINKLESS: OFlag = OFlag::O_NOFOLLOW
    .union(OFlag::O_NONBLOCK)
    .union(OFlag::O_CLOEXEC);
#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Folder,
    File,
    /// A link, a pipe or whatever else.
    Other,
}

/// What an entry is, its link not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) kind: Kind,
    pub(super) stamp: Stamp,
}

#[derive(Debug)]
pub(super) struct Folder {
    path: PathBuf,
    #[cfg(unix)]
    handle: File,
}

/// What is in a folder, by names that are text.
#[derive(Debug, Default)]
pub(super) struct Listing {
    pub(super) names: Vec<String>,
    /// There is more than what is named.
    pub(super) is_cut: bool,
}

impl Folder {
    /// A folder where the settings put it; `None` when there is none.
    pub(super) fn open(path: &Path) -> io::Result<Option<Self>> {
        #[cfg(unix)]
        {
            let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC;
            found(nix::fcntl::open(path, flags, Mode::empty())).map(|handle| {
                handle.map(|handle| Self {
                    path: path.to_owned(),
                    handle: File::from(handle),
                })
            })
        }
        #[cfg(windows)]
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => Ok(Some(Self {
                path: path.to_owned(),
            })),
            Ok(_) => Err(io::ErrorKind::NotADirectory.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The folder `name` right in this one; `None` when there is nothing by that name. A link or
    /// a file by that name is an error.
    pub(super) fn child(&self, name: &str) -> io::Result<Option<Self>> {
        check_name(name)?;
        let path = self.path.join(name);
        #[cfg(unix)]
        {
            let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | LINKLESS;
            let handle = found(nix::fcntl::openat(&self.handle, name, flags, Mode::empty()))?;
            Ok(handle.map(|handle| Self {
                path,
                handle: File::from(handle),
            }))
        }
        #[cfg(windows)]
        match self.entry(name)? {
            Some(entry) if entry.kind == Kind::Folder => Ok(Some(Self { path })),
            Some(_) => Err(io::ErrorKind::NotADirectory.into()),
            None => Ok(None),
        }
    }

    /// The folder `name` right in this one, made for this user alone when there is none.
    pub(super) fn make(&self, name: &str) -> io::Result<Self> {
        if let Some(folder) = self.child(name)? {
            return Ok(folder);
        }
        #[cfg(unix)]
        let made =
            nix::sys::stat::mkdirat(&self.handle, name, Mode::S_IRWXU).map_err(io::Error::from);
        #[cfg(windows)]
        let made = fs::create_dir(self.path.join(name));
        // Somebody else may have made it meanwhile, which the next look tells.
        let folder = self.child(name)?;
        folder.ok_or_else(|| made.err().unwrap_or_else(gone))
    }

    /// The folder at `parts` below this one, made on the way with `is_made`.
    pub(super) fn below(&self, parts: &[String], is_made: bool) -> io::Result<Option<Self>> {
        let mut current = self.again()?;
        for part in parts {
            current = if is_made {
                current.make(part)?
            } else {
                match current.child(part)? {
                    Some(folder) => folder,
                    None => return Ok(None),
                }
            };
        }
        Ok(Some(current))
    }

    pub(super) fn again(&self) -> io::Result<Self> {
        Ok(Self {
            path: self.path.clone(),
            #[cfg(unix)]
            handle: self.handle.try_clone()?,
        })
    }

    pub(super) fn list(&self) -> io::Result<Listing> {
        let mut listing = Listing::default();
        let mut seen = 0;
        let mut take = |name: Option<String>| {
            seen += 1;
            match name {
                Some(name) if seen <= MAX_ENTRIES => listing.names.push(name),
                _ => listing.is_cut = true,
            }
            seen <= MAX_ENTRIES
        };
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;

            let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC;
            // A handle of its own, so that listing does not move this one's position.
            let mut entries = nix::dir::Dir::openat(&self.handle, ".", flags, Mode::empty())?;
            for entry in entries.iter() {
                let entry = entry?;
                let name = entry.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                let name = std::ffi::OsStr::from_bytes(name).to_str();
                if !take(name.map(str::to_owned)) {
                    break;
                }
            }
        }
        #[cfg(windows)]
        for entry in fs::read_dir(&self.path)? {
            if !take(entry?.file_name().into_string().ok()) {
                break;
            }
        }
        listing.names.sort_unstable();
        Ok(listing)
    }

    /// `None` when there is nothing by that name.
    pub(super) fn entry(&self, name: &str) -> io::Result<Option<Entry>> {
        check_name(name)?;
        #[cfg(unix)]
        {
            let stat = nix::sys::stat::fstatat(&self.handle, name, AtFlags::AT_SYMLINK_NOFOLLOW);
            Ok(found(stat)?.map(|stat| Entry::of_raw(&stat)))
        }
        #[cfg(windows)]
        match fs::symlink_metadata(self.path.join(name)) {
            Ok(metadata) => Ok(Some(Entry::of(&metadata))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The plain file `name`, opened to be read; `None` when there is none by that name.
    pub(super) fn file(&self, name: &str) -> io::Result<Option<File>> {
        self.opened(name, Access::Read)
    }

    /// The same, for lines to be added at its end.
    pub(super) fn end_of(&self, name: &str) -> io::Result<File> {
        self.opened(name, Access::Append)?.ok_or_else(gone)
    }

    fn opened(&self, name: &str, access: Access) -> io::Result<Option<File>> {
        check_name(name)?;
        #[cfg(unix)]
        let file = {
            let access = match access {
                Access::Read => OFlag::O_RDONLY,
                Access::Append => OFlag::O_WRONLY | OFlag::O_APPEND,
                Access::Write => OFlag::O_RDWR,
            };
            let handle = nix::fcntl::openat(&self.handle, name, access | LINKLESS, Mode::empty());
            match found(handle)? {
                Some(handle) => File::from(handle),
                None => return Ok(None),
            }
        };
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt as _;

            let mut options = fs::OpenOptions::new();
            match access {
                Access::Read => options.read(true),
                Access::Append => options.append(true),
                Access::Write => options.read(true).write(true),
            };
            options.custom_flags(OPEN_REPARSE_POINT);
            match options.open(self.path.join(name)) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error),
            }
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("not a plain file"));
        }
        Ok(Some(file))
    }

    /// Makes the file `name` of the first `length` bytes of `source`, all at once; `false` when
    /// there is something by that name already.
    pub(super) fn publish(
        &self,
        name: &str,
        source: &File,
        length: u64,
        modified: SystemTime,
    ) -> io::Result<bool> {
        check_name(name)?;
        let part = part_name();
        let filled = self.fill(&part, source, length, modified);
        let made = filled.map(|()| self.link(&part, name));
        // The file keeps what it holds. By two names Linux could not open it on Windows.
        let _ = insist(|| self.unlink(&part));
        match made? {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => {
                tracing::debug!(%error, "no hard links here: copying a conversation's file in place");
                self.fill_in_place(name, source, length, modified)
            }
        }
    }

    /// The same where a disk has no hard links. Others see the file from its first line on and
    /// may add to it, which leaves every line there; `false` then too.
    pub(super) fn fill_in_place(
        &self,
        name: &str,
        source: &File,
        length: u64,
        modified: SystemTime,
    ) -> io::Result<bool> {
        let file = match self.create(name, Access::Append) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(error) => return Err(error),
        };
        copy(source, &file, 0, length)?;
        let is_alone = file.metadata()?.len() == length;
        if is_alone {
            file.set_modified(modified)?;
        }
        file.sync_all()?;
        Ok(is_alone)
    }

    fn fill(&self, name: &str, source: &File, length: u64, modified: SystemTime) -> io::Result<()> {
        if let Some(file) = self.clone_of(name, source) {
            let copied = file.metadata()?.len();
            if copied < length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            if copied > length {
                file.set_len(length)?;
            }
            return file.set_modified(modified);
        }
        let file = self.create(name, Access::Write)?;
        copy(source, &file, 0, length)?;
        file.set_modified(modified)?;
        file.sync_all()
    }

    /// A copy that shares its blocks with `source`, where the disk can do that.
    #[cfg(unix)]
    fn clone_of(&self, name: &str, source: &File) -> Option<File> {
        use std::os::unix::fs::PermissionsExt as _;

        cm_platform::clone_file_into(source, &self.handle, name).ok()?;
        let private = fs::Permissions::from_mode(0o600);
        let file = self
            .opened(name, Access::Read)
            .ok()
            .flatten()
            .filter(|file| file.set_permissions(private).is_ok())
            .and_then(|_| self.opened(name, Access::Write).ok().flatten());
        if file.is_none() {
            // Out of the way of the copy that is made instead.
            let _ = self.unlink(name);
        }
        file
    }

    #[cfg(windows)]
    fn clone_of(&self, _: &str, _: &File) -> Option<File> {
        None
    }

    /// A new file for this user alone.
    fn create(&self, name: &str, access: Access) -> io::Result<File> {
        let is_added_to = matches!(access, Access::Append);
        #[cfg(unix)]
        {
            let mut flags = OFlag::O_RDWR | OFlag::O_CREAT | OFlag::O_EXCL | LINKLESS;
            flags.set(OFlag::O_APPEND, is_added_to);
            let private = Mode::S_IRUSR | Mode::S_IWUSR;
            let handle = nix::fcntl::openat(&self.handle, name, flags, private)?;
            Ok(File::from(handle))
        }
        #[cfg(windows)]
        {
            let mut options = fs::OpenOptions::new();
            options.read(true).create_new(true);
            if is_added_to {
                options.append(true);
            } else {
                options.write(true);
            }
            options.open(self.path.join(name))
        }
    }

    /// Never replaces what is there.
    fn link(&self, from: &str, to: &str) -> io::Result<()> {
        #[cfg(unix)]
        {
            let flags = AtFlags::empty();
            Ok(nix::unistd::linkat(
                &self.handle,
                from,
                &self.handle,
                to,
                flags,
            )?)
        }
        #[cfg(windows)]
        fs::hard_link(self.path.join(from), self.path.join(to))
    }

    fn unlink(&self, name: &str) -> io::Result<()> {
        #[cfg(unix)]
        {
            let flags = nix::unistd::UnlinkatFlags::NoRemoveDir;
            Ok(nix::unistd::unlinkat(&self.handle, name, flags)?)
        }
        #[cfg(windows)]
        fs::remove_file(self.path.join(name))
    }

    /// Removes what copies that were broken off left here.
    pub(super) fn tidy(&self) {
        let is_left = |begun: u64| begun.saturating_add(BROKEN_OFF) < now();
        for name in self.list().unwrap_or_default().names {
            if begun_at(&name).is_some_and(is_left) {
                let _ = self.unlink(&name);
            }
        }
    }

    /// Moves the entry `name` into `to`, where nothing may be called `new_name` yet.
    pub(super) fn hand_over(&self, name: &str, to: &Self, new_name: &str) -> io::Result<()> {
        check_name(name)?;
        if to.entry(new_name)?.is_some() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        #[cfg(unix)]
        {
            let (from, to) = (&self.handle, &to.handle);
            Ok(nix::fcntl::renameat(from, name, to, new_name)?)
        }
        #[cfg(windows)]
        fs::rename(self.path.join(name), to.path.join(new_name))
    }
}

impl Entry {
    #[cfg(unix)]
    fn of_raw(stat: &nix::sys::stat::FileStat) -> Self {
        use cm_conversations::nanoseconds;
        use nix::libc;

        // dev_t is signed on macOS: widened the way MetadataExt::dev does.
        #[allow(clippy::unnecessary_cast)]
        let device = stat.st_dev as u64;
        Self {
            kind: match stat.st_mode & libc::S_IFMT {
                libc::S_IFDIR => Kind::Folder,
                libc::S_IFREG => Kind::File,
                _ => Kind::Other,
            },
            stamp: Stamp {
                identity: (device, stat.st_ino),
                length: u64::try_from(stat.st_size).unwrap_or(0),
                modified: nanoseconds(stat.st_mtime, stat.st_mtime_nsec),
                changed: nanoseconds(stat.st_ctime, stat.st_ctime_nsec),
            },
        }
    }

    #[cfg(windows)]
    fn of(metadata: &fs::Metadata) -> Self {
        let kind = metadata.file_type();
        Self {
            kind: if kind.is_dir() {
                Kind::Folder
            } else if kind.is_file() {
                Kind::File
            } else {
                Kind::Other
            },
            stamp: stamp_of(metadata),
        }
    }
}

/// Windows times count from 1601 in units of 100 ns. A listing notes no identity: the time a
/// file was made stands for it.
#[cfg(windows)]
fn stamp_of(metadata: &fs::Metadata) -> Stamp {
    use std::os::windows::fs::MetadataExt as _;

    let nanoseconds = |time: u64| i128::from(time) * 100;
    Stamp {
        identity: (0, 0),
        length: metadata.file_size(),
        modified: nanoseconds(metadata.last_write_time()),
        changed: nanoseconds(metadata.creation_time()),
    }
}

#[cfg(unix)]
fn stamp_of(metadata: &fs::Metadata) -> Stamp {
    Stamp::of(metadata)
}

impl Source for Folder {
    fn stamp(&self) -> io::Result<Stamp> {
        #[cfg(unix)]
        let metadata = self.handle.metadata()?;
        #[cfg(windows)]
        let metadata = fs::symlink_metadata(&self.path)?;
        Ok(stamp_of(&metadata))
    }

    fn records(&self, limit: usize) -> io::Result<Option<Vec<(String, Stamp)>>> {
        let listing = self.list()?;
        let mut records = Vec::new();
        for name in listing.names.into_iter().filter(|name| is_protected(name)) {
            if let Some(stamp) = self.record(&name)? {
                records.push((name, stamp));
            }
        }
        Ok((!listing.is_cut && records.len() <= limit).then_some(records))
    }

    fn record(&self, name: &str) -> io::Result<Option<Stamp>> {
        let entry = self.entry(name)?;
        Ok(entry
            .filter(|entry| entry.kind == Kind::File)
            .map(|entry| entry.stamp))
    }

    fn open(&self, name: &str) -> io::Result<Option<(File, Stamp)>> {
        if self.record(name)?.is_none() {
            return Ok(None);
        }
        let Some(file) = self.file(name)? else {
            return Ok(None);
        };
        let stamp = stamp_of(&file.metadata()?);
        Ok(Some((file, stamp)))
    }
}

#[derive(Clone, Copy)]
enum Access {
    Read,
    Append,
    Write,
}

/// Copies the bytes from `start` to `end` to the end of `target`, each write ending with a line
/// where it can.
pub(super) fn copy(source: &File, mut target: &File, start: u64, end: u64) -> io::Result<()> {
    let mut start = start;
    while start < end {
        let mut bytes = read_range(source, start, CHUNK.min(end - start))?;
        if bytes.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if start + (bytes.len() as u64) < end
            && let Some(at) = bytes.iter().rposition(|byte| *byte == b'\n')
        {
            bytes.truncate(at + 1);
        }
        target.write_all(&bytes)?;
        start += bytes.len() as u64;
    }
    Ok(())
}

/// Tries again for a while what Windows refuses because somebody has it open just then.
pub(super) fn insist(mut act: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    for _ in 1..TRIES {
        match act() {
            Err(error)
                if cfg!(windows)
                    && matches!(
                        error.raw_os_error(),
                        Some(ACCESS_DENIED | SHARING_VIOLATION)
                    ) => {}
            done => return done,
        }
        std::thread::sleep(TRY_PAUSE);
    }
    act()
}

pub(super) fn part_name() -> String {
    let id = Uuid::new_v4().simple();
    format!("{}{:x}-{id}{}", PART.0, now(), PART.1)
}

fn begun_at(part: &str) -> Option<u64> {
    let name = part.strip_prefix(PART.0)?.strip_suffix(PART.1)?;
    let (time, id) = name.split_once('-')?;
    Uuid::try_parse(id).ok()?;
    u64::from_str_radix(time, 16).ok()
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

#[cfg(unix)]
fn found<T>(result: nix::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(nix::errno::Errno::ENOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn gone() -> io::Error {
    io::ErrorKind::NotFound.into()
}

/// A name that stays in its folder.
fn check_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\0'])
        || (cfg!(windows) && name.contains(['\\', ':']))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}
