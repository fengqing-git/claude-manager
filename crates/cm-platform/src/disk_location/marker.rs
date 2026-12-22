//! `location.json`, which marks a folder as a location: its id, and the build it belongs to.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use cm_model::Profile;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::system;
use crate::{check_private_file, open_without_links, protect_private_file};

const FILE: &str = "location.json";
/// The marker before it is whole. A location's folder holding nothing else was never finished.
const UNFINISHED: &str = "location.json.tmp";
const FORMAT: u32 = 1;
const MAX_BYTES: u64 = 4096;

/// What a location's folder says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskLocationMarker {
    /// Random. A disk made elsewhere can claim any owner and permissions, but not this.
    pub id: Uuid,
    pub profile: Profile,
}

#[derive(Serialize, Deserialize)]
struct Record {
    format: u32,
    id: Uuid,
    profile: Profile,
}

/// Reads which location the folder `root` is, changing nothing. Blocking.
///
/// `NotFound`: there is no folder or no marker, as when its disk is not connected.
/// `PermissionDenied`: the system refused, and then the error carries its code, or the folder or
/// the marker has another owner or permissions that let others in. `InvalidData`: the marker is
/// no marker this version knows. Any other error is the system's own.
pub fn read_disk_location(root: &Path) -> io::Result<DiskLocationMarker> {
    read(root, check_private_file)
}

/// The marker in `root`, once `check` lets both the folder and the file through.
pub(super) fn read(
    root: &Path,
    check: fn(&File) -> io::Result<()>,
) -> io::Result<DiskLocationMarker> {
    // On Windows nothing can take the folder's place while it is open.
    let folder = system::open_folder(root)?;
    check(&folder)?;
    let file = open_without_links(&root.join(FILE))?;
    check(&file)?;
    let mut text = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut text)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(invalid("the location's marker is too long"));
    }
    let record: Record = serde_json::from_slice(&text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if record.format != FORMAT {
        return Err(invalid("the location's marker has an unknown format"));
    }
    Ok(DiskLocationMarker {
        id: record.id,
        profile: record.profile,
    })
}

/// Marks the folder `root`, which is private already, all at once.
pub(super) fn write(root: &Path, marker: DiskLocationMarker) -> io::Result<()> {
    let [unfinished, finished] = [UNFINISHED, FILE].map(|name| root.join(name));
    match fs::remove_file(&unfinished) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let text = serde_json::to_vec(&Record {
        format: FORMAT,
        id: marker.id,
        profile: marker.profile,
    })?;
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options.open(&unfinished)?
    };
    // Held until it has its name: a virus scanner that looks at it can't get in the way.
    #[cfg(windows)]
    let mut file = crate::WindowsAtomicFile::open(&unfinished, &finished)?;
    close(&unfinished)?;
    file.write_all(&text)?;
    file.sync_all()?;
    #[cfg(unix)]
    fs::rename(&unfinished, &finished)?;
    #[cfg(windows)]
    file.replace()?;
    sync_folder(root)
}

/// Takes back the permissions of a location that is this user's but was opened to others, as
/// copying it to another disk does.
pub(super) fn protect(root: &Path) -> io::Result<()> {
    close(&root.join(FILE))
}

fn close(file: &Path) -> io::Result<()> {
    protect_private_file(file, &open_without_links(file)?)
}

/// Whether `folder` has a marker, as far as the system tells: one that cannot be read counts.
pub(super) fn may_be_in(folder: &Path) -> bool {
    !fs::symlink_metadata(folder.join(FILE))
        .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// Whether `root` holds nothing but a marker that was never finished, and what Finder leaves in
/// folders it shows.
pub(super) fn is_unfinished(root: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        if name != UNFINISHED && name != ".DS_Store" {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Makes what was just created in `folder` outlast a power cut.
pub(super) fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(folder)?.sync_all()?;
    #[cfg(windows)]
    let _ = folder;
    Ok(())
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
