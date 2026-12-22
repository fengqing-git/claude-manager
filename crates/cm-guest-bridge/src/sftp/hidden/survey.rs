//! Which hidden folders lie inside each share, and the identities they have on disk.
use super::{Identity, Name, Rules, locations, starts};
use crate::sftp::platform::{self, Directory};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

/// Hidden folder identities kept; past that the ones seen longest ago go.
const REMEMBERED: usize = 256;

/// The identities of the hidden folders, the last seen last. Kept across share changes, so one
/// the host renames stays hidden, and shared, so an answer that comes late counts at once.
#[derive(Default)]
pub(super) struct Remembered(Mutex<Vec<Identity>>);

impl Remembered {
    pub(super) fn add(&self, found: &Found) {
        let Some(identity) = found.identity else {
            return;
        };
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|known| *known != identity);
        known.push(identity);
        if known.len() > REMEMBERED {
            known.remove(0);
        }
    }

    pub(super) fn contains(&self, identity: Identity) -> bool {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.contains(&identity)
    }
}

/// An absolute path as compared components; on Windows the first is the drive.
pub(super) struct Key {
    names: Vec<Name>,
    /// Components before the first folder name: the drive on Windows, none on unix.
    base: usize,
}

impl Key {
    fn new(path: &Path) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let mut names = Vec::new();
        let mut base = 0;
        for component in path.components() {
            match component {
                Component::Prefix(prefix) => {
                    names.push(Name::new(&drive(prefix.kind(), prefix.as_os_str())));
                    base = 1;
                }
                Component::RootDir => {}
                Component::Normal(name) => names.push(Name::new(name)),
                Component::CurDir | Component::ParentDir => return None,
            }
        }
        Some(Self { names, base })
    }

    fn contains(&self, inner: &Self) -> bool {
        self.names.len() < inner.names.len() && starts(&inner.names, &self.names)
    }

    /// Whether both are on one drive; on unix every path is.
    pub(super) fn is_on_drive_of(&self, other: &Self) -> bool {
        starts(&self.names, &other.names[..other.base])
    }
}

/// `C:` names the same drive with or without the verbatim `\\?\` prefix.
fn drive(prefix: Prefix<'_>, raw: &OsStr) -> OsString {
    match prefix {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            format!("{}:", char::from(letter)).into()
        }
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let mut text = OsString::from(r"\\");
            text.push(server);
            text.push(r"\");
            text.push(share);
            text
        }
        _ => raw.to_owned(),
    }
}

/// A folder to hide.
pub(super) struct Folder {
    path: PathBuf,
    pub(super) key: Key,
    /// A disk location, whose disk may never answer; otherwise one of Claude Manager's own
    /// folders, on the disk it cannot do without.
    pub(super) is_location: bool,
    /// A look at the location has not come back.
    pub(super) is_looked_at: AtomicBool,
}

impl Folder {
    fn new(path: PathBuf) -> Option<Self> {
        let key = Key::new(&path).filter(|key| key.names.len() > key.base)?;
        let name = path.file_name().and_then(OsStr::to_str);
        Some(Self {
            is_location: name.is_some_and(locations::is_name),
            is_looked_at: AtomicBool::new(false),
            path,
            key,
        })
    }

    /// Blocks for as long as its disk takes.
    pub(super) fn look(&self) -> Found {
        let mut above = Vec::new();
        let walked = self.walk(&mut above).inspect_err(|error| {
            // A missing folder is still hidden by its path.
            if error.kind() != io::ErrorKind::NotFound {
                tracing::debug!(kind = ?error.kind(), "could not open a hidden folder");
            }
        });
        Found {
            above,
            identity: walked.ok(),
        }
    }

    /// Opens the folder from its drive's root without following links, noting the folders on
    /// the way.
    fn walk(&self, above: &mut Vec<(usize, Identity)>) -> io::Result<Identity> {
        let start: PathBuf = self
            .path
            .components()
            .take_while(|component| !matches!(component, Component::Normal(_)))
            .collect();
        let base = self.key.base;
        let mut directory = Directory::root(&start)?;
        for (index, name) in self.key.names[base..].iter().enumerate() {
            above.push((base + index, platform::identity(directory.file())?));
            directory = directory.child(&name.real)?;
        }
        platform::identity(directory.file())
    }
}

/// What a look at a hidden folder found.
pub(super) struct Found {
    /// The existing folders above it, each with how many components of its path lead there.
    above: Vec<(usize, Identity)>,
    /// Its own identity while it exists.
    identity: Option<Identity>,
}

type Look = dyn Fn(&Folder) -> Found + Send + Sync;

pub(in crate::sftp) struct Hidden {
    pub(super) folders: Vec<Arc<Folder>>,
    pub(super) look: Arc<Look>,
    pub(super) remembered: Arc<Remembered>,
}

impl Hidden {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self::with_look(paths, Folder::look)
    }

    pub(super) fn with_look(
        paths: Vec<PathBuf>,
        look: impl Fn(&Folder) -> Found + Send + Sync + 'static,
    ) -> Self {
        let mut folders = Vec::new();
        for path in paths {
            match Folder::new(path) {
                Some(folder) => folders.push(Arc::new(folder)),
                None => tracing::warn!("ignoring a hidden folder that is not below a drive root"),
            }
        }
        Self {
            folders,
            look: Arc::new(look),
            remembered: Arc::default(),
        }
    }

    /// Looks at the hidden folders for shares at `roots`, remembering their identities. Waits
    /// for Claude Manager's own folders, and only a moment for disk locations.
    pub fn survey<'a>(&self, roots: impl Iterator<Item = &'a Path>) -> Survey<'_> {
        let roots: Vec<Key> = roots.filter_map(Key::new).collect();
        let mut found = Vec::new();
        for (index, folder) in self.folders.iter().enumerate() {
            if !folder.is_location {
                let seen = (self.look)(folder);
                self.remembered.add(&seen);
                found.push((index, seen));
            }
        }
        found.extend(self.look_at_locations(&roots));
        Survey {
            hidden: self,
            found,
        }
    }
}

pub(in crate::sftp) struct Survey<'a> {
    hidden: &'a Hidden,
    /// What the looks that came back found, by the hidden folder's index.
    found: Vec<(usize, Found)>,
}

impl Survey<'_> {
    /// The rules of a share rooted at `root`; `None` when no hidden folder lies strictly inside,
    /// matched by path and, against another name for the root, by identity.
    pub fn rules(&self, root: &Path, identity: Identity) -> Option<Arc<Rules>> {
        if self.hidden.folders.is_empty() {
            return None;
        }
        let root = Key::new(root);
        let mut chains: Vec<Vec<Name>> = Vec::new();
        for (index, folder) in self.hidden.folders.iter().enumerate() {
            let key = &folder.key;
            let by_path = root
                .as_ref()
                .filter(|root| root.contains(key))
                .map(|root| root.names.len());
            let by_identity = self
                .found
                .iter()
                .filter(|(looked_at, _)| *looked_at == index)
                .flat_map(|(_, found)| &found.above)
                .filter(|(_, above)| *above == identity)
                .map(|(depth, _)| *depth);
            for depth in by_path.into_iter().chain(by_identity) {
                let chain = &key.names[depth..];
                if !chains
                    .iter()
                    .any(|known| known.len() == chain.len() && starts(known, chain))
                {
                    chains.push(chain.to_vec());
                }
            }
        }
        (!chains.is_empty()).then(|| {
            Arc::new(Rules {
                chains,
                remembered: self.hidden.remembered.clone(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn drive_matches_with_or_without_the_verbatim_prefix() {
        let share = Key::new(Path::new(r"c:\Users\Alice")).unwrap();
        let hidden = Key::new(Path::new(r"\\?\C:\Users\alice\.local\bin")).unwrap();
        assert!(share.contains(&hidden));
        assert!(!hidden.contains(&share));
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_is_the_same_in_any_spelling() {
        let key = |path: &str| Key::new(Path::new(path)).unwrap();
        let location = key(r"D:\vms\Claude Manager Linux");
        assert!(key(r"d:\work").is_on_drive_of(&location));
        assert!(key(r"\\?\D:\").is_on_drive_of(&location));
        assert!(!key(r"C:\vms").is_on_drive_of(&location));
    }

    #[cfg(unix)]
    #[test]
    fn only_strictly_inner_paths_are_contained() {
        let share = Key::new(Path::new("/Users/Alice")).unwrap();
        let hidden = Key::new(Path::new("/users/alice/.local/bin")).unwrap();
        assert!(share.contains(&hidden));
        assert!(!share.contains(&Key::new(Path::new("/Users/Alice")).unwrap()));
        assert!(!hidden.contains(&share));
        assert!(Key::new(Path::new("relative/bin")).is_none());
        assert!(Key::new(Path::new("/Users/../etc")).is_none());
    }
}
