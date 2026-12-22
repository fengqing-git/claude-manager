//! The conversations the goals ran: their own now, and those they started over from a brief,
//! which stay the goal's. The chat service hides them from every account's lists; a goal that
//! goes shows its conversations again. The core keeps a goal's current session; the ones before
//! it are in `<goal>.sessions`, one a line.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use cm_proto::chat::is_session_id;

use super::files::{self, Kind};
use super::lock;
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

/// Sessions one goal keeps at most; the oldest go first, and show.
const MAX_GOAL_SESSIONS: usize = 1024;
const MAX_BYTES: usize = 64 * 1024;

/// By goal, oldest first; the last is the one it runs now.
#[derive(Default)]
pub(super) struct Owned(Mutex<HashMap<String, Vec<String>>>);

/// The sessions kept for `goal`. Blocking.
fn read(folder: &Path, goal: &str) -> Vec<String> {
    let bytes = files::read(folder, goal, Kind::Sessions, MAX_BYTES).unwrap_or_default();
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::trim)
        .filter(|session| is_session_id(session))
        .map(str::to_owned)
        .take(MAX_GOAL_SESSIONS)
        .collect()
}

/// Keeps `sessions` for `goal`. Blocking.
fn keep(folder: &Path, goal: &str, sessions: &[String]) {
    if let Err(error) = files::keep(folder, goal, Kind::Sessions, sessions.join("\n").as_bytes()) {
        tracing::warn!(goal, kind = ?error.kind(), "could not keep a goal's sessions");
    }
}

/// Hides every session kept in `folders`, whatever goal's.
pub(super) async fn hide(daemon: &Daemon, folders: [PathBuf; 2]) {
    let hidden = tokio::task::spawn_blocking(move || {
        folders
            .iter()
            .flat_map(|folder| kept(folder))
            .flat_map(|(_, sessions)| sessions)
            .collect::<HashSet<String>>()
    })
    .await;
    if let Ok(hidden) = hidden {
        daemon.chat.hidden.set_leads(hidden);
    }
}

/// What is on disk, by goal. Blocking.
fn kept(folder: &Path) -> HashMap<String, Vec<String>> {
    files::goals(folder, Kind::Sessions)
        .into_iter()
        .map(|goal| {
            let sessions = read(folder, &goal);
            (goal, sessions)
        })
        .collect()
}

impl Owned {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Vec<String>>> {
        lock(&self.0)
    }

    fn tell(daemon: &Daemon, goals: &HashMap<String, Vec<String>>) {
        let hidden: HashSet<String> = goals.values().flatten().cloned().collect();
        daemon.chat.hidden.set_leads(hidden);
    }

    /// Reads every goal's again; those of goals nobody could read are on disk all the same, and
    /// stay hidden.
    pub(super) async fn reload(
        &self,
        daemon: &Daemon,
        folder: &Path,
        goals: Option<Vec<LeadGoal>>,
    ) {
        let folder = folder.to_owned();
        let read_goals = tokio::task::spawn_blocking(move || {
            let Some(goals) = goals else {
                return kept(&folder);
            };
            goals
                .into_iter()
                .map(|goal| {
                    let mut sessions = read(&folder, &goal.id);
                    if let Some(current) = goal.session {
                        sessions.retain(|own| *own != current);
                        sessions.push(current);
                    }
                    (goal.id, sessions)
                })
                .filter(|(_, sessions)| !sessions.is_empty())
                .collect::<HashMap<_, _>>()
        })
        .await
        .unwrap_or_default();
        let mut owned = self.lock();
        *owned = read_goals;
        Self::tell(daemon, &owned);
    }

    /// `goal` runs `session` now; the ones it ran before stay its own.
    pub(super) async fn goal_session(
        &self,
        daemon: &Daemon,
        folder: &Path,
        goal: &str,
        session: &str,
    ) {
        let kept = {
            let mut owned = self.lock();
            let known = owned.entry(goal.to_owned()).or_default();
            if known.last().map(String::as_str) == Some(session) {
                return;
            }
            known.retain(|own| own != session);
            known.push(session.to_owned());
            let extra = known.len().saturating_sub(MAX_GOAL_SESSIONS);
            known.drain(..extra);
            let kept = known.clone();
            Self::tell(daemon, &owned);
            kept
        };
        let (folder, goal) = (folder.to_owned(), goal.to_owned());
        let _ = tokio::task::spawn_blocking(move || keep(&folder, &goal, &kept)).await;
    }

    /// The conversations `goal` ran besides `session`, the latest first.
    pub(super) fn before(&self, goal: &str, session: &str) -> Vec<String> {
        let owned = self.lock();
        let sessions = owned.get(goal).into_iter().flatten().rev();
        sessions.filter(|own| *own != session).cloned().collect()
    }

    /// `goal` goes: its conversations show again.
    pub(super) fn forget(&self, daemon: &Daemon, goal: &str) {
        let mut owned = self.lock();
        if owned.remove(goal).is_some() {
            Self::tell(daemon, &owned);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

    #[test]
    fn a_goals_sessions_are_kept_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("crew-leads");
        keep(&folder, "oabc12", &[FIRST.to_owned(), SECOND.to_owned()]);
        assert_eq!(read(&folder, "oabc12"), [FIRST, SECOND]);
        std::fs::write(folder.join("oabc12.sessions"), format!("{FIRST}\n../x\n")).unwrap();
        assert_eq!(
            read(&folder, "oabc12"),
            [FIRST],
            "only session ids are read back"
        );
        assert_eq!(
            kept(&folder),
            HashMap::from([("oabc12".to_owned(), vec![FIRST.to_owned()])]),
            "known without the goals themselves"
        );
        keep(&folder, "../x", &[FIRST.to_owned()]);
        assert!(!dir.path().join("x.sessions").exists());
    }
}
