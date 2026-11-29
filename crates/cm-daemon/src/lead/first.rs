//! A goal's first message, kept until a lead's Claude Code took it: no lead may be able to
//! take the goal when it is made, and the daemon may restart before one can. In
//! `<data>/leads/<goal>.txt`, private; the name is only ever a checked goal id.

use std::io;
use std::path::{Path, PathBuf};

use cm_proto::is_goal_id;

fn file(folder: &Path, goal: &str) -> Option<PathBuf> {
    is_goal_id(goal).then(|| folder.join(format!("{goal}.txt")))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "not a goal id")
}

/// Keeps `text` for `goal`. Blocking.
pub(super) fn keep(folder: &Path, goal: &str, text: &str) -> io::Result<()> {
    file(folder, goal).ok_or_else(invalid)?;
    cm_platform::create_private_dir(folder).map_err(io::Error::other)?;
    crate::chat_host::files::replace_file(folder, &format!("{goal}.txt"), text.as_bytes())
}

/// What waits for `goal`, if anything. Blocking.
pub(super) fn read(folder: &Path, goal: &str) -> Option<String> {
    let path = file(folder, goal)?;
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.get(..cm_proto::MAX_GOAL_TEXT_BYTES).unwrap_or(&bytes);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// It went in, or the goal is gone. Blocking.
pub(super) fn forget(folder: &Path, goal: &str) {
    if let Some(path) = file(folder, goal)
        && let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(goal, error = %crate::errors::Chain(&error), "could not remove a goal's first message");
    }
}

/// Removes what waits for goals that are gone. Blocking.
pub(super) fn keep_only(folder: &Path, goals: &[String]) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let goal = name.strip_suffix(".txt").unwrap_or_default();
        if is_goal_id(goal) && !goals.iter().any(|kept| kept == goal) {
            forget(folder, goal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_first_message_until_it_went_in() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("leads");
        keep(&folder, "oabc12", "Fix the login page").unwrap();
        assert_eq!(
            read(&folder, "oabc12").as_deref(),
            Some("Fix the login page")
        );
        forget(&folder, "oabc12");
        assert_eq!(read(&folder, "oabc12"), None);
        keep(&folder, "oabc12", "a").unwrap();
        keep(&folder, "oxyz99", "b").unwrap();
        keep_only(&folder, &["oxyz99".to_owned()]);
        assert_eq!(read(&folder, "oabc12"), None, "its goal is gone");
        assert_eq!(read(&folder, "oxyz99").as_deref(), Some("b"));
        assert!(
            keep(&folder, "../x", "no").is_err(),
            "only goal ids name files"
        );
    }
}
