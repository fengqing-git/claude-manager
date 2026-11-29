//! Which hidden folders lie inside each share, and the identities they have on disk.
use super::{Identity, Name, Rules, starts};
use crate::sftp::platform::{self, Directory};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

/// Hidden folder identities kept across share changes, so one the host renames stays hidden.
const REMEMBERED: usize = 64;

/// An absolute path as compared components; on Windows the first is the drive.
struct Key {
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

pub(in crate::sftp) struct Hidden {
    folders: Vec<(PathBuf, Key)>,
}

impl Hidden {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let mut folders = Vec::new();
        for path in paths {
            match Key::new(&path) {
                Some(key) if key.names.len() > key.base => folders.push((path, key)),
                _ => tracing::warn!("ignoring a hidden folder that is not below a drive root"),
            }
        }
        Self { folders }
    }

    /// Opens each hidden folder from its drive's root without following links, noting the
    /// folders on the way and remembering the hidden folder's own identity.
    pub fn survey(&self, remembered: &mut Vec<Identity>) -> Survey<'_> {
        let mut above = Vec::new();
        for (folder, (path, key)) in self.folders.iter().enumerate() {
            let walked = walk(path, key, |depth, identity| {
                above.push(Above {
                    identity,
                    folder,
                    depth,
                });
            });
            match walked {
                Ok(identity) => {
                    remembered.retain(|known| *known != identity);
                    remembered.push(identity);
                    if remembered.len() > REMEMBERED {
                        remembered.remove(0);
                    }
                }
                // A missing folder is still hidden by its path.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::debug!(kind = ?error.kind(), "could not open a hidden folder")
                }
            }
        }
        Survey {
            hidden: self,
            identities: remembered.as_slice().into(),
            above,
        }
    }
}

fn walk(path: &Path, key: &Key, mut above: impl FnMut(usize, Identity)) -> io::Result<Identity> {
    let start: PathBuf = path
        .components()
        .take_while(|component| !matches!(component, Component::Normal(_)))
        .collect();
    let mut directory = Directory::root(&start)?;
    for (index, name) in key.names[key.base..].iter().enumerate() {
        above(key.base + index, platform::identity(directory.file())?);
        directory = directory.child(&name.real)?;
    }
    platform::identity(directory.file())
}

/// An existing folder above a hidden one: the first `depth` components of its path.
struct Above {
    identity: Identity,
    folder: usize,
    depth: usize,
}

pub(in crate::sftp) struct Survey<'a> {
    hidden: &'a Hidden,
    identities: Arc<[Identity]>,
    above: Vec<Above>,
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
        for (folder, (_, key)) in self.hidden.folders.iter().enumerate() {
            let by_path = root
                .as_ref()
                .filter(|root| root.contains(key))
                .map(|root| root.names.len());
            let by_identity = self
                .above
                .iter()
                .filter(|above| above.folder == folder && above.identity == identity)
                .map(|above| above.depth);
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
                identities: self.identities.clone(),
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
