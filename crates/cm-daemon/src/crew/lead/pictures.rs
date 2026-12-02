//! Pictures of what the person said to a goal, until Claude Code took the message they came with:
//! a file each in `<data>/crew-leads/<goal>.pictures`, private (0700 and 0600), bounded in number
//! and bytes. Ids the daemon made name the files; the messages (`pending`) name the ids.

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_proto::is_goal_id;

const EXTENSION: &str = "pictures";
/// The most one goal keeps at once.
const MAX_PICTURES: usize = 40;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

fn is_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn folder_of(folder: &Path, goal: &str) -> Option<PathBuf> {
    is_goal_id(goal).then(|| folder.join(format!("{goal}.{EXTENSION}")))
}

fn path(folder: &Path, goal: &str, id: &str) -> Option<PathBuf> {
    is_id(id)
        .then(|| folder_of(folder, goal).map(|own| own.join(id)))
        .flatten()
}

/// How many are kept in `own`, and their bytes.
fn kept(own: &Path) -> (usize, u64) {
    std::fs::read_dir(own).map_or((0, 0), |entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.metadata().ok())
            .fold((0, 0), |(count, bytes), found| {
                (count + 1, bytes + found.len())
            })
    })
}

/// Keeps `pictures` for `goal`; their ids, or `None` when there is no room for them. Blocking.
pub(super) fn keep(
    folder: &Path,
    goal: &str,
    pictures: &[Arc<Vec<u8>>],
) -> io::Result<Option<Vec<String>>> {
    if pictures.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let own = folder_of(folder, goal)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a goal id"))?;
    let (count, bytes) = kept(&own);
    let adding: u64 = pictures.iter().map(|picture| picture.len() as u64).sum();
    if count + pictures.len() > MAX_PICTURES || bytes + adding > MAX_BYTES {
        return Ok(None);
    }
    for private in [folder, own.as_path()] {
        cm_platform::create_private_dir(private).map_err(io::Error::other)?;
    }
    let mut ids = Vec::new();
    for picture in pictures {
        let id = uuid::Uuid::new_v4().simple().to_string();
        if let Err(error) = crate::chat_host::files::replace_file(&own, &id, picture) {
            forget(folder, goal, &ids);
            return Err(error);
        }
        ids.push(id);
    }
    Ok(Some(ids))
}

/// Blocking.
pub(super) fn read(folder: &Path, goal: &str, id: &str) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path(folder, goal, id)?).ok()?;
    let mut bytes = Vec::new();
    let max = cm_proto::MAX_STEER_IMAGE_BYTES as u64;
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty() && bytes.len() as u64 <= max).then_some(bytes)
}

/// Blocking.
pub(super) fn forget<'a>(folder: &Path, goal: &str, ids: impl IntoIterator<Item = &'a String>) {
    for id in ids {
        if let Some(path) = path(folder, goal, id) {
            remove(goal, std::fs::remove_file(path));
        }
    }
    if let Some(own) = folder_of(folder, goal) {
        // Only once it is empty.
        let _ = std::fs::remove_dir(own);
    }
}

/// Blocking.
pub(super) fn forget_all(folder: &Path, goal: &str) {
    if let Some(own) = folder_of(folder, goal) {
        remove(goal, std::fs::remove_dir_all(own));
    }
}

/// Removes what none of `goal`'s messages names: one that was not kept in the end. Blocking.
pub(super) fn keep_only(folder: &Path, goal: &str, named: &HashSet<String>) {
    let Some(entries) = folder_of(folder, goal).and_then(|own| std::fs::read_dir(own).ok()) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if !named.contains(&*entry.file_name().to_string_lossy()) {
            remove(goal, std::fs::remove_file(entry.path()));
        }
    }
    forget(folder, goal, []);
}

/// The goals that have any. Blocking.
pub(super) fn goals(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let (goal, extension) = name.split_once('.')?;
            (extension == EXTENSION && is_goal_id(goal)).then(|| goal.to_owned())
        })
        .collect()
}

fn remove(goal: &str, removed: io::Result<()>) {
    if let Err(error) = removed
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(goal, error = ?error.kind(), "could not remove a goal's pictures");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOAL: &str = "oabc12";

    fn image(bytes: usize) -> Arc<Vec<u8>> {
        Arc::new(vec![7; bytes])
    }

    #[test]
    fn pictures_are_private_files_until_their_message_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let ids = keep(&folder, GOAL, &[image(3), image(5)]).unwrap().unwrap();
        assert_eq!(read(&folder, GOAL, &ids[1]).unwrap().len(), 5);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            let own = folder.join(format!("{GOAL}.pictures"));
            assert_eq!(mode(&own), 0o700);
            assert_eq!(mode(&own.join(&ids[0])), 0o600);
        }
        assert_eq!(goals(&folder), [GOAL]);
        forget(&folder, GOAL, &ids[..1]);
        assert!(read(&folder, GOAL, &ids[0]).is_none());
        keep_only(&folder, GOAL, &HashSet::new());
        assert!(goals(&folder).is_empty(), "its folder goes with the last");
    }

    #[test]
    fn one_goal_keeps_only_so_many() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        let five: Vec<Arc<Vec<u8>>> = (0..5).map(|_| image(1)).collect();
        for _ in 0..MAX_PICTURES / 5 {
            assert!(keep(&folder, GOAL, &five).unwrap().is_some());
        }
        assert!(keep(&folder, GOAL, &five[..1]).unwrap().is_none());
        forget_all(&folder, GOAL);
        assert!(keep(&folder, GOAL, &five).unwrap().is_some());
    }

    #[test]
    fn only_ids_of_the_daemons_own_name_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        std::fs::create_dir_all(folder.join(format!("{GOAL}.pictures"))).unwrap();
        std::fs::write(folder.join("oabc12.txt"), "words").unwrap();
        for id in ["../oabc12.txt", "", "/etc/hosts", "ABCDEF"] {
            assert!(read(&folder, GOAL, id).is_none(), "{id}");
        }
        forget(&folder, GOAL, &["../oabc12.txt".to_owned()]);
        assert!(folder.join("oabc12.txt").exists());
        assert!(keep(&folder, "../x", &[image(1)]).is_err());
    }
}
