//! Following a path, link by link, to the folder it leads to, without ever leaving this
//! computer's own disks. The path comes from a conversation record, which an account's Linux may
//! have written: looking at a network or automounted file system from here would connect to
//! whatever it names, past the account's proxy, and could hang. So every step is compared with
//! the mounted file systems before it is looked at. Folders are told apart by what they are
//! (device and inode), not by how they are written. Only their metadata is read.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use crate::mounts::{Mount, mounted};

const MAX_LINKS: usize = 32;
const MAX_STEPS: usize = 512;
/// Paths one follower remembers the way of.
const MAX_REMEMBERED: usize = 1024;
/// `SF_DATALESS`: a placeholder whose entries a cloud provider fetches when looked up.
pub(crate) const DATALESS: u32 = 0x4000_0000;
/// Where the firmlinked parts of the disk also are.
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// A folder on the way from the root, inclusive, to where a path leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) name: String,
    device: u64,
    inode: u64,
}

impl Step {
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        (self.device, self.inode) == (other.device, other.inode)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Followed {
    /// The folders from the root to the one it leads to.
    To(Vec<Step>),
    /// There is no such folder now, or it is somewhere that is not looked at.
    Nowhere,
}

/// Follows each path at most once, on the disks as they are when the first is followed.
#[derive(Default)]
pub(crate) struct Follower {
    disks: OnceCell<Option<Disks>>,
    known: RefCell<HashMap<String, Followed>>,
}

impl Follower {
    pub(crate) fn follow(&self, path: &str) -> Followed {
        if let Some(known) = self.known.borrow().get(path) {
            return known.clone();
        }
        let disks = self.disks.get_or_init(Disks::now).as_ref();
        let found = disks.map_or(Followed::Nowhere, |disks| disks.follow(path));
        let mut known = self.known.borrow_mut();
        if known.len() < MAX_REMEMBERED {
            known.insert(path.to_owned(), found.clone());
        }
        found
    }
}

/// The file systems of this computer's own disks, as they are mounted now.
struct Disks {
    devices: HashSet<u64>,
    /// Where every other file system is mounted, in lower case.
    avoided: Vec<String>,
}

impl Disks {
    /// `None` when the mounted file systems cannot be told.
    fn now() -> Option<Self> {
        mounted().map(|mounts| Self::of(&mounts))
    }

    fn of(mounts: &[Mount]) -> Self {
        let (local, others): (Vec<&Mount>, Vec<&Mount>) =
            mounts.iter().partition(|mount| mount.is_local);
        let avoided: Vec<String> = others.into_iter().map(|mount| plain(&mount.path)).collect();
        let devices = local
            .into_iter()
            .filter(|mount| !is_at_or_below(&plain(&mount.path), &avoided))
            .filter_map(|mount| fs::symlink_metadata(&mount.path).ok())
            .map(|metadata| metadata.dev())
            .collect();
        Self { devices, avoided }
    }

    fn follow(&self, path: &str) -> Followed {
        self.steps(Path::new(path))
            .map_or(Followed::Nowhere, Followed::To)
    }

    fn steps(&self, path: &Path) -> Option<Vec<Step>> {
        let mut at = PathBuf::from("/");
        let mut steps = vec![self.look(&at, OsStr::new("")).and_then(folder)?];
        let mut pending: VecDeque<OsString> = VecDeque::new();
        queue(&mut pending, path)?;
        let mut links = 0;
        let mut looked = 0;
        while let Some(name) = pending.pop_front() {
            looked += 1;
            if looked > MAX_STEPS {
                return None;
            }
            if name == ".." {
                if steps.len() > 1 {
                    steps.pop();
                    at.pop();
                }
                continue;
            }
            at.push(&name);
            match self.look(&at, &name)? {
                Found::Folder(step) => steps.push(step),
                Found::Link => {
                    links += 1;
                    if links > MAX_LINKS {
                        return None;
                    }
                    let target = fs::read_link(&at).ok()?;
                    if target.is_absolute() {
                        at = PathBuf::from("/");
                        steps.truncate(1);
                    } else {
                        at.pop();
                    }
                    queue(&mut pending, &target)?;
                }
                Found::Other => return None,
            }
        }
        Some(steps)
    }

    /// What is at `path`, whose parent is a folder already looked at; `None` when nothing is, or
    /// it is not on one of the disks.
    fn look(&self, path: &Path, name: &OsStr) -> Option<Found> {
        if is_at_or_below(&plain(path), &self.avoided) {
            return None;
        }
        let metadata = fs::symlink_metadata(path).ok()?;
        if !self.devices.contains(&metadata.dev()) || is_placeholder(&metadata) {
            return None;
        }
        if metadata.is_symlink() {
            return Some(Found::Link);
        }
        if !metadata.is_dir() {
            return Some(Found::Other);
        }
        Some(Found::Folder(Step {
            name: name.to_str()?.to_owned(),
            device: metadata.dev(),
            inode: metadata.ino(),
        }))
    }
}

enum Found {
    Folder(Step),
    Link,
    Other,
}

fn folder(found: Found) -> Option<Step> {
    match found {
        Found::Folder(step) => Some(step),
        Found::Link | Found::Other => None,
    }
}

fn is_placeholder(metadata: &Metadata) -> bool {
    metadata.st_flags() & DATALESS != 0
}

/// The parts of `path` go in front of what is pending.
fn queue(pending: &mut VecDeque<OsString>, path: &Path) -> Option<()> {
    let parts: Vec<OsString> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_owned()),
            Component::ParentDir => Some("..".into()),
            Component::RootDir | Component::CurDir | Component::Prefix(_) => None,
        })
        .collect();
    if parts.len() + pending.len() > MAX_STEPS {
        return None;
    }
    for part in parts.into_iter().rev() {
        pending.push_front(part);
    }
    Some(())
}

/// A path as mounted file systems are compared: in lower case, without the firmlinks' prefix.
fn plain(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = path
        .strip_prefix(DATA_VOLUME)
        .filter(|rest| rest.starts_with('/'))
        .unwrap_or(&path);
    path.to_lowercase()
}

fn is_at_or_below(path: &str, mounts: &[String]) -> bool {
    mounts.iter().any(|mount| {
        path.strip_prefix(mount.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn scratch() -> (tempfile::TempDir, PathBuf) {
        let guard = tempfile::tempdir().unwrap();
        let base = guard.path().canonicalize().unwrap();
        (guard, base)
    }

    fn steps(disks: &Disks, path: &Path) -> Option<Vec<Step>> {
        match disks.follow(path.to_str().unwrap()) {
            Followed::To(steps) => Some(steps),
            Followed::Nowhere => None,
        }
    }

    fn mount(path: &Path, is_local: bool) -> Mount {
        Mount {
            path: path.to_owned(),
            is_local,
        }
    }

    #[test]
    fn follows_links_to_the_folder_itself() {
        let (_guard, base) = scratch();
        fs::create_dir_all(base.join("real/sub")).unwrap();
        fs::create_dir(base.join("links")).unwrap();
        symlink(base.join("real"), base.join("links/whole")).unwrap();
        symlink("../real/sub/..", base.join("links/part")).unwrap();
        symlink("whole/sub", base.join("links/chain")).unwrap();
        let disks = Disks::now().unwrap();
        let real = steps(&disks, &base.join("real")).unwrap();
        for link in ["links/whole", "links/part", "links/chain/.."] {
            assert_eq!(steps(&disks, &base.join(link)).unwrap(), real, "{link}");
        }
        assert_eq!(
            steps(&disks, &base.join("links/chain")),
            steps(&disks, &base.join("real/sub"))
        );
        assert_eq!(real.last().map(|step| step.name.as_str()), Some("real"));
    }

    #[test]
    fn finds_nothing_where_nothing_is() {
        let (_guard, base) = scratch();
        fs::write(base.join("file"), b"x").unwrap();
        symlink("missing", base.join("dangling")).unwrap();
        symlink("loop", base.join("loop")).unwrap();
        let disks = Disks::now().unwrap();
        for path in [
            "missing",
            "file",
            "file/below",
            "dangling",
            "loop",
            "loop/x",
        ] {
            assert_eq!(steps(&disks, &base.join(path)), None, "{path}");
        }
    }

    #[test]
    fn never_looks_at_what_is_mounted_from_elsewhere() {
        let (_guard, base) = scratch();
        fs::create_dir_all(base.join("share/project")).unwrap();
        fs::create_dir(base.join("here")).unwrap();
        symlink(base.join("share/project"), base.join("here/link")).unwrap();
        let mounts = [
            mount(Path::new("/"), true),
            mount(&base, true),
            mount(&base.join("SHARE"), false),
        ];
        let disks = Disks::of(&mounts);
        assert!(steps(&disks, &base.join("here")).is_some());
        for path in [
            "share",
            "share/project",
            "here/link",
            "here/../Share/project",
        ] {
            assert_eq!(steps(&disks, &base.join(path)), None, "{path}");
        }
        let through_the_data_volume =
            Path::new(DATA_VOLUME).join(base.join("share").strip_prefix("/").unwrap());
        assert_eq!(steps(&disks, &through_the_data_volume), None);
        // A disk that is in no list is not one of this computer's.
        assert_eq!(steps(&Disks::of(&[]), &base.join("here")), None);
    }

    #[test]
    fn an_automounted_folder_is_not_one_of_the_disks() {
        let mounts = mounted().unwrap();
        assert!(mounts.iter().any(|mount| mount.path == Path::new("/")));
        for mount in mounts.iter().filter(|mount| !mount.is_local) {
            let disks = Disks::of(&mounts);
            assert_eq!(steps(&disks, &mount.path), None, "{}", mount.path.display());
            assert_eq!(steps(&disks, &mount.path.join("anything")), None);
        }
    }
}
