//! `.cm-move.json`, in the folders a move makes or leaves behind: which move and account they
//! belong to, so that nothing else is ever deleted.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::place::marker_in;

pub(super) const NAME: &str = ".cm-move.json";
const FORMAT: u32 = 1;
const MAX_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum State {
    /// Has never been the account's disk.
    Copying,
    /// The account's disk since the move switched to it, until the move is over.
    Current,
    /// The disk the account had before the move switched.
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Marker {
    format: u32,
    pub(super) account: InstanceId,
    #[serde(rename = "move")]
    pub(super) move_id: Uuid,
    pub(super) state: State,
    /// Linux started from the copy on the computer that made it: what is newer than the marker
    /// may be from there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    started: bool,
}

impl Marker {
    pub(super) fn new(account: InstanceId, move_id: Uuid, state: State) -> Self {
        Self {
            format: FORMAT,
            account,
            move_id,
            state,
            started: false,
        }
    }

    /// What the disk of `account` says once another computer than the one that moved it uses it:
    /// instead of a move the account itself, whose id no move has. To any version that is the
    /// marker of a move it does not know.
    fn in_use(account: InstanceId, before: State) -> Self {
        let state = match before {
            State::Copying | State::Current => State::Current,
            // Still not the last disk the account had.
            State::Left => State::Left,
        };
        Self::new(account, account.as_uuid(), state)
    }

    /// Whether [`note_start`] had the disk say that another computer uses it.
    pub(super) fn is_in_use(&self) -> bool {
        self.move_id == self.account.as_uuid()
    }
}

/// `None` without a marker; one that cannot be understood is `InvalidData`.
pub(super) fn read(folder: &Path) -> io::Result<Option<Marker>> {
    let file = match cm_platform::open_without_links(&folder.join(NAME)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut content = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut content)?;
    let marker: Marker = serde_json::from_slice(&content)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if marker.format != FORMAT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the marker of a move has an unknown format",
        ));
    }
    Ok(Some(marker))
}

/// Replaces the marker in one step and waits until it is on the disk.
pub(super) fn write(folder: &Path, marker: &Marker) -> io::Result<()> {
    let json = serde_json::to_vec(marker).map_err(io::Error::other)?;
    let path = folder.join(NAME);
    let temporary = folder.join(format!("{NAME}.new"));
    let mut file = private_file(&temporary)?;
    file.write_all(&json)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, &path)?;
    super::files::flush_folder(folder)
}

pub(super) fn remove(folder: &Path) -> io::Result<()> {
    match std::fs::remove_file(folder.join(NAME)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => super::files::flush_folder(folder),
    }
}

/// Whether nothing changed the disk in `folder` after its marker was written. Blocks. The marker
/// comes when no Linux can write there any more, so whatever is newer is another computer's work
/// or a Linux that started from there all the same.
pub(super) fn is_untouched(folder: &Path) -> io::Result<bool> {
    let marked: SystemTime = std::fs::symlink_metadata(folder.join(NAME))?.modified()?;
    super::files::is_untouched_since(folder, marked)
}

/// Whether the move `move_id` made `folder` or left it behind. Blocks. A folder without a marker,
/// or with one nobody can read, is not, nor is an original that was used since.
pub(crate) fn is_copy_of(folder: &Path, move_id: Uuid) -> io::Result<bool> {
    match of_move(folder, move_id)? {
        Some(marker) if marker.state == State::Left => is_untouched(folder),
        marker => Ok(marker.is_some()),
    }
}

/// [`is_copy_of`], and no other computer used the folder since: a copy that says that it is the
/// account's disk can be started from as well as an original, and what was written then is nowhere
/// else. Blocks.
pub(crate) fn is_unused(folder: &Path, move_id: Uuid) -> io::Result<bool> {
    match of_move(folder, move_id)? {
        None => Ok(false),
        // Its content comes after this marker.
        Some(marker) if marker.state == State::Copying => Ok(true),
        Some(marker) if marker.state == State::Current && marker.started => Ok(true),
        Some(_) => is_untouched(folder),
    }
}

/// Whether `account` used the disk in `folder` on a computer that did not move it there, as
/// [`note_start`] has it say. Blocks.
pub(crate) fn is_in_use(folder: &Path, account: InstanceId) -> io::Result<bool> {
    let marker = marker_in(folder)?;
    Ok(marker.is_some_and(|marker| marker.is_in_use() && marker.account == account))
}

/// Has the disk of `account` in `folder` say that Linux starts from it here, if it has a marker;
/// `own` is the account's move that this computer knows of. Blocks. The computer of any other move
/// may still want to delete the folder, and by the files' times alone it cannot tell that it is in
/// use when a clock was wrong.
pub(super) fn note_start(folder: &Path, account: InstanceId, own: Option<Uuid>) -> io::Result<()> {
    let Some(marker) = marker_in(folder)? else {
        return Ok(());
    };
    let noted = if own != Some(marker.move_id) {
        Marker::in_use(account, marker.state)
    } else if marker.state == State::Current {
        Marker {
            started: true,
            ..marker
        }
    } else {
        // A power cut took the switch back, and the move undoes the rest.
        return Ok(());
    };
    if noted == marker {
        return Ok(());
    }
    write(folder, &noted)
}

/// Whether the move `move_id` made `folder`, rather than left it behind. Blocks. The marker of
/// such a copy only names the move, however late it was written; that of an original also tells
/// since when nobody used it.
pub(crate) fn is_made_by(folder: &Path, move_id: Uuid) -> io::Result<bool> {
    let marker = of_move(folder, move_id)?;
    Ok(marker.is_some_and(|marker| marker.state != State::Left))
}

/// The marker in `folder`, if it is of the move `move_id`.
fn of_move(folder: &Path, move_id: Uuid) -> io::Result<Option<Marker>> {
    let marker = match read(folder) {
        Err(error) if error.kind() == io::ErrorKind::InvalidData => None,
        read => read?,
    };
    Ok(marker.filter(|marker| marker.move_id == move_id))
}

/// Whether `name` is the marker or a part of one that was being written.
pub(crate) fn is_marker(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(NAME))
        .is_some_and(|rest| rest.is_empty() || rest == ".new")
}

fn private_file(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_names_its_account_move_and_state() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(read(folder.path()).unwrap(), None);
        let (account, id) = (InstanceId::generate(), Uuid::new_v4());
        for state in [State::Copying, State::Current, State::Left] {
            let marker = Marker::new(account, id, state);
            write(folder.path(), &marker).unwrap();
            assert_eq!(read(folder.path()).unwrap(), Some(marker));
        }
        let text = std::fs::read_to_string(folder.path().join(NAME)).unwrap();
        assert_eq!(
            text,
            format!(r#"{{"format":1,"account":"{account}","move":"{id}","state":"left"}}"#)
        );
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        remove(folder.path()).unwrap();
        remove(folder.path()).unwrap();
        assert_eq!(read(folder.path()).unwrap(), None);
    }

    #[test]
    fn only_the_same_move_owns_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        assert!(!is_copy_of(folder.path(), id).unwrap());
        write(
            folder.path(),
            &Marker::new(InstanceId::generate(), id, State::Copying),
        )
        .unwrap();
        assert!(is_copy_of(folder.path(), id).unwrap());
        assert!(!is_copy_of(folder.path(), Uuid::new_v4()).unwrap());
        for broken in ["", "{", r#"{"format":2}"#] {
            std::fs::write(folder.path().join(NAME), broken).unwrap();
            assert!(!is_copy_of(folder.path(), id).unwrap(), "{broken}");
            assert_eq!(
                read(folder.path()).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn an_original_used_since_belongs_to_no_move() {
        let folder = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let disk = folder.path().join("disk.img");
        for (state, stays_ours) in [
            (State::Copying, true),
            (State::Current, true),
            (State::Left, false),
        ] {
            std::fs::write(&disk, "original").unwrap();
            let marker = Marker::new(InstanceId::generate(), id, state);
            write(folder.path(), &marker).unwrap();
            assert!(is_copy_of(folder.path(), id).unwrap(), "{state:?}");
            assert_eq!(is_made_by(folder.path(), id).unwrap(), stays_ours);
            assert!(!is_made_by(folder.path(), Uuid::new_v4()).unwrap());
            let later = SystemTime::now() + std::time::Duration::from_secs(1);
            let file = File::options().write(true).open(&disk).unwrap();
            file.set_modified(later).unwrap();
            assert_eq!(
                is_copy_of(folder.path(), id).unwrap(),
                stays_ours,
                "{state:?}"
            );
        }
    }

    fn put(folder: &Path, account: InstanceId, move_id: Uuid, state: State) {
        std::fs::write(folder.join("disk.img"), "disk").unwrap();
        write(folder, &Marker::new(account, move_id, state)).unwrap();
    }

    /// The disk in `folder` was written so many seconds after its marker.
    fn written(folder: &Path, seconds: i64) {
        let marked = std::fs::metadata(folder.join(NAME)).unwrap().modified();
        let apart = std::time::Duration::from_secs(seconds.unsigned_abs());
        let at = if seconds < 0 {
            marked.unwrap() - apart
        } else {
            marked.unwrap() + apart
        };
        let disk = File::options().write(true).open(folder.join("disk.img"));
        disk.unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn a_copy_written_after_its_marker_was_used() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let (account, id) = (InstanceId::generate(), Uuid::new_v4());
        for (state, may_be_newer) in [
            (State::Copying, true),
            (State::Current, false),
            (State::Left, false),
        ] {
            put(folder, account, id, state);
            written(folder, -1);
            assert!(is_unused(folder, id).unwrap(), "{state:?}");
            assert!(!is_unused(folder, Uuid::new_v4()).unwrap());
            written(folder, 1);
            assert_eq!(is_unused(folder, id).unwrap(), may_be_newer, "{state:?}");
        }
        std::fs::create_dir(folder.join("snapshots")).unwrap();
        put(folder, account, id, State::Current);
        assert!(!is_unused(folder, id).unwrap(), "no move copies a folder");
    }

    /// What is newer in a copy may be from the computer that made it.
    #[test]
    fn a_start_from_the_move_s_own_copy_is_noted() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let (account, id) = (InstanceId::generate(), Uuid::new_v4());
        put(folder, account, id, State::Current);
        for _ in 0..2 {
            note_start(folder, account, Some(id)).unwrap();
            written(folder, 1);
            assert!(is_unused(folder, id).unwrap());
            assert!(is_copy_of(folder, id).unwrap() && is_made_by(folder, id).unwrap());
            assert!(!is_in_use(folder, account).unwrap());
        }
        // The next thing its move says of it takes that back.
        put(folder, account, id, State::Current);
        written(folder, 1);
        assert!(!is_unused(folder, id).unwrap());

        for state in [State::Copying, State::Left] {
            put(folder, account, id, state);
            note_start(folder, account, Some(id)).unwrap();
            let same = Some(Marker::new(account, id, state));
            assert_eq!(read(folder).unwrap(), same);
        }
    }

    /// Its clock may be wrong, so the times of the files say nothing.
    #[test]
    fn a_disk_that_another_computer_started_from_is_of_no_move() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let (account, id) = (InstanceId::generate(), Uuid::new_v4());
        for (state, then) in [
            (State::Copying, State::Current),
            (State::Current, State::Current),
            (State::Left, State::Left),
        ] {
            for own in [None, Some(Uuid::new_v4())] {
                put(folder, account, id, state);
                note_start(folder, account, own).unwrap();
                note_start(folder, account, own).unwrap();
                let marker = read(folder).unwrap().unwrap();
                assert_eq!((marker.account, marker.state), (account, then));
                written(folder, -3600);
                assert!(!is_unused(folder, id).unwrap(), "{state:?}");
                assert!(!is_copy_of(folder, id).unwrap(), "{state:?}");
                assert!(is_in_use(folder, account).unwrap());
                assert!(!is_in_use(folder, InstanceId::generate()).unwrap());
            }
        }
    }

    #[test]
    fn a_disk_without_a_marker_gets_none() {
        let folder = tempfile::tempdir().unwrap();
        let account = InstanceId::generate();
        note_start(&folder.path().join("nowhere"), account, None).unwrap();
        note_start(folder.path(), account, None).unwrap();
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        // Nobody can tell whose it is.
        std::fs::write(folder.path().join(NAME), "{").unwrap();
        note_start(folder.path(), account, None).unwrap();
        assert_eq!(std::fs::read(folder.path().join(NAME)).unwrap(), b"{");
    }

    /// Versions that know nothing of starts read what is written now, and leave the disk alone.
    #[test]
    fn older_versions_understand_what_is_noted() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let (account, id) = (InstanceId::generate(), Uuid::new_v4());
        let text = || std::fs::read_to_string(folder.join(NAME)).unwrap();
        put(folder, account, id, State::Left);
        note_start(folder, account, None).unwrap();
        let used =
            format!(r#"{{"format":1,"account":"{account}","move":"{account}","state":"left"}}"#);
        assert_eq!(text(), used);
        put(folder, account, id, State::Current);
        note_start(folder, account, Some(id)).unwrap();
        let started = format!(
            r#"{{"format":1,"account":"{account}","move":"{id}","state":"current","started":true}}"#
        );
        assert_eq!(text(), started);
    }

    #[test]
    fn a_half_written_marker_is_known_by_its_name() {
        for (name, is_ours) in [
            (".cm-move.json", true),
            (".cm-move.json.new", true),
            (".cm-move.json.old", false),
            ("disk.img", false),
        ] {
            assert_eq!(is_marker(std::ffi::OsStr::new(name)), is_ours, "{name}");
        }
    }
}
