//! What the goals' 駕駛員 conversations keep on disk, in `<data>/crew-leads`, private (0700 and
//! 0600): `<goal>.txt` its first message, `<goal>.next` what else waits to go in and how it
//! stood, `<goal>.sessions` every conversation it ran, `<goal>.started` what the one it runs was
//! started with, `<goal>.pictures` the pictures of what waits, `<goal>.notes` the notes its leads
//! wrote before a planned switch. Only checked goal ids name files.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use cm_proto::is_goal_id;

use super::pictures;
use crate::crew::lead_port::{CrewForLead, LeadGoal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    First,
    Next,
    Sessions,
    Started,
    Notes,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::First,
        Self::Next,
        Self::Sessions,
        Self::Started,
        Self::Notes,
    ];

    fn extension(self) -> &'static str {
        match self {
            Self::First => "txt",
            Self::Next => "next",
            Self::Sessions => "sessions",
            Self::Started => "started",
            Self::Notes => "notes",
        }
    }
}

fn name(goal: &str, kind: Kind) -> Option<String> {
    is_goal_id(goal).then(|| format!("{goal}.{}", kind.extension()))
}

fn path(folder: &Path, goal: &str, kind: Kind) -> Option<PathBuf> {
    Some(folder.join(name(goal, kind)?))
}

/// At most `max` bytes of it. Blocking.
pub(super) fn read(folder: &Path, goal: &str, kind: Kind, max: usize) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path(folder, goal, kind)?).ok()?;
    let mut bytes = Vec::new();
    let limit = u64::try_from(max).unwrap_or(u64::MAX);
    file.take(limit).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Blocking.
pub(super) fn keep(folder: &Path, goal: &str, kind: Kind, bytes: &[u8]) -> io::Result<()> {
    let name = name(goal, kind)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a goal id"))?;
    cm_platform::create_private_dir(folder).map_err(io::Error::other)?;
    crate::chat_host::files::replace_file(folder, &name, bytes)
}

/// Blocking.
pub(super) fn forget(folder: &Path, goal: &str, kind: Kind) {
    if let Some(path) = path(folder, goal, kind)
        && let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(goal, ?kind, error = ?error.kind(), "could not remove what a goal's conversation kept");
    }
}

/// `goal`'s first message, while it waits. Blocking.
pub(super) fn first(folder: &Path, goal: &str) -> Option<String> {
    let bytes = read(folder, goal, Kind::First, cm_proto::MAX_GOAL_TEXT_BYTES)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `goal`'s first message and since when it waits. Blocking.
pub(super) fn first_at(folder: &Path, goal: &str) -> Option<(String, jiff::Timestamp)> {
    let text = first(folder, goal)?;
    let at = std::fs::metadata(path(folder, goal, Kind::First)?)
        .and_then(|kept| kept.modified())
        .ok()
        .and_then(|at| jiff::Timestamp::try_from(at).ok())
        .unwrap_or_else(jiff::Timestamp::now);
    Some((text, at))
}

/// Everything kept for `goal` goes. Blocking.
pub(super) fn forget_all(folder: &Path, goal: &str) {
    for kind in Kind::ALL {
        forget(folder, goal, kind);
    }
    pictures::forget_all(folder, goal);
}

/// Every goal there is, read from the store without a failure: a list that is empty because it
/// could not be read is no word that the goals are gone.
pub(super) struct Loaded(Vec<LeadGoal>);

impl Loaded {
    pub(super) fn of(core: &dyn CrewForLead) -> Option<Self> {
        core.is_loaded().then(|| Self(core.goals()))
    }

    pub(super) fn ids(&self) -> Vec<String> {
        self.0.iter().map(|goal| goal.id.clone()).collect()
    }

    pub(super) fn into_goals(self) -> Vec<LeadGoal> {
        self.0
    }
}

/// Removes what is kept for goals that are gone. Blocking.
pub(super) fn keep_only(folder: &Path, loaded: &Loaded) {
    let is_gone = |goal: &String| !loaded.0.iter().any(|kept| kept.id == *goal);
    for kind in Kind::ALL {
        for goal in goals(folder, kind).into_iter().filter(is_gone) {
            forget(folder, &goal, kind);
        }
    }
    for goal in pictures::goals(folder).into_iter().filter(is_gone) {
        pictures::forget_all(folder, &goal);
    }
}

/// The goals something of `kind` is kept for. Blocking.
pub(super) fn goals(folder: &Path, kind: Kind) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let (goal, extension) = name.split_once('.')?;
            (extension == kind.extension() && is_goal_id(goal)).then(|| goal.to_owned())
        })
        .collect()
}

/// Takes over what the old 協作 (`<data>/leads`) kept for `goals`, whose ids stay; what it kept
/// is moved, so it is taken over once. Blocking.
pub(super) fn take_over(old: &Path, folder: &Path, goals: &[String]) {
    for goal in goals {
        for kind in Kind::ALL {
            let (Some(from), Some(to)) = (path(old, goal, kind), path(folder, goal, kind)) else {
                continue;
            };
            if to.exists() || !from.exists() {
                continue;
            }
            let moved = cm_platform::create_private_dir(folder)
                .map_err(io::Error::other)
                .and_then(|()| std::fs::rename(&from, &to));
            if let Err(error) = moved {
                tracing::warn!(goal, ?kind, error = ?error.kind(), "could not take over what a goal's conversation kept before");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal(id: &str) -> LeadGoal {
        LeadGoal {
            id: id.to_owned(),
            project: String::new(),
            title: String::new(),
            folder: String::new(),
            session: None,
            lead: None,
            wanted: None,
            is_archived: false,
            lead_changes: Vec::new(),
        }
    }

    #[test]
    fn keeps_private_files_by_goal_until_the_goal_goes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        keep(&folder, "oabc12", Kind::First, b"Fix the login page").unwrap();
        keep(&folder, "oxyz99", Kind::Next, b"{}").unwrap();
        assert_eq!(
            read(&folder, "oabc12", Kind::First, 1024).as_deref(),
            Some(&b"Fix the login page"[..])
        );
        assert_eq!(
            read(&folder, "oabc12", Kind::First, 3).unwrap(),
            b"Fix",
            "bounded"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&folder.join("oabc12.txt")), 0o600);
        }
        assert_eq!(goals(&folder, Kind::Next), ["oxyz99"]);
        keep_only(&folder, &Loaded(vec![goal("oxyz99")]));
        assert!(
            read(&folder, "oabc12", Kind::First, 9).is_none(),
            "its goal is gone"
        );
        assert!(read(&folder, "oxyz99", Kind::Next, 9).is_some());
        forget_all(&folder, "oxyz99");
        assert!(read(&folder, "oxyz99", Kind::Next, 9).is_none());
        assert!(
            keep(&folder, "../x", Kind::First, b"no").is_err(),
            "only goal ids name files"
        );
    }

    #[test]
    fn takes_over_what_the_old_goals_kept_once() {
        let dir = tempfile::tempdir().unwrap();
        let (old, folder) = (dir.path().join("leads"), dir.path().join("crew-leads"));
        keep(&old, "oabc12", Kind::Sessions, b"s1").unwrap();
        keep(&old, "ogone1", Kind::First, b"text").unwrap();
        take_over(&old, &folder, &["oabc12".to_owned()]);
        assert_eq!(read(&folder, "oabc12", Kind::Sessions, 9).unwrap(), b"s1");
        assert!(read(&old, "oabc12", Kind::Sessions, 9).is_none());
        assert!(
            read(&folder, "ogone1", Kind::First, 9).is_none(),
            "not a goal any more"
        );
        forget_all(&folder, "oabc12");
        take_over(&old, &folder, &["oabc12".to_owned()]);
        assert!(read(&folder, "oabc12", Kind::Sessions, 9).is_none());
    }
}
