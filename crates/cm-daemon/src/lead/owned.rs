//! The sessions teams own (`docs/role-teams.md`〈不出現在帳號頁〉): every conversation a goal
//! ever ran (its own, and those it started over from a brief, which stay the goal's: owner
//! decision of 2026-11-27), and the session of every task of a team (not the old tasks, which
//! belong to their main account). The chat service hides them from every account's lists; a
//! team that is deleted takes its goals and tasks along, and their conversations show again.
//!
//! The store keeps a goal's current session; the ones before it are kept in
//! `<data>/leads/<goal>.sessions`, one a line.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_proto::TeamJob;
use cm_proto::chat::is_session_id;

use crate::daemon::Daemon;

/// Sessions one goal keeps at most; the oldest go first.
const MAX_GOAL_SESSIONS: usize = 64;

#[derive(Default)]
struct Sessions {
    /// By goal, oldest first; the last is the one it runs now.
    goals: HashMap<String, Vec<String>>,
    /// By task.
    jobs: HashMap<String, String>,
}

#[derive(Default)]
pub(super) struct Owned(Mutex<Sessions>);

/// The session of a task a team owns, if it has one yet.
fn team_session(job: &TeamJob) -> Option<&str> {
    let place = job.place.as_ref()?;
    (!place.is_legacy).then_some(job.session.as_deref()?)
}

fn file(folder: &Path, goal: &str) -> Option<PathBuf> {
    cm_proto::is_goal_id(goal).then(|| folder.join(format!("{goal}.sessions")))
}

/// The sessions kept for `goal`. Blocking.
fn read(folder: &Path, goal: &str) -> Vec<String> {
    let Some(path) = file(folder, goal) else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|session| is_session_id(session))
        .map(str::to_owned)
        .take(MAX_GOAL_SESSIONS)
        .collect()
}

/// Keeps `sessions` for `goal`. Blocking.
fn keep(folder: &Path, goal: &str, sessions: &[String]) {
    if file(folder, goal).is_none() {
        return;
    }
    let text = sessions.join("\n");
    let kept = cm_platform::create_private_dir(folder)
        .map_err(std::io::Error::other)
        .and_then(|()| {
            crate::chat_host::files::replace_file(
                folder,
                &format!("{goal}.sessions"),
                text.as_bytes(),
            )
        });
    if let Err(error) = kept {
        tracing::warn!(goal, error = %crate::errors::Chain(&error), "could not keep a goal's sessions");
    }
}

/// Removes what is kept for goals that are gone. Blocking.
pub(super) fn keep_only(folder: &Path, goals: &[String]) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let goal = name.strip_suffix(".sessions").unwrap_or_default();
        if cm_proto::is_goal_id(goal) && !goals.iter().any(|kept| kept == goal) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl Owned {
    fn lock(&self) -> MutexGuard<'_, Sessions> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(daemon: &Daemon, sessions: &Sessions) {
        let hidden: HashSet<String> = sessions
            .goals
            .values()
            .flatten()
            .chain(sessions.jobs.values())
            .cloned()
            .collect();
        daemon.chat.hidden.set(hidden);
    }

    /// Reads every goal and task again.
    pub(super) async fn reload(&self, daemon: &Daemon) {
        let goals = match daemon.store.call(|store| store.all_team_goals()).await {
            Ok(goals) => goals,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the teams' goals");
                return;
            }
        };
        let folder = super::Leads::first_folder(daemon);
        let read_goals = tokio::task::spawn_blocking(move || {
            goals
                .into_iter()
                .map(|goal| {
                    let mut sessions = read(&folder, &goal.id);
                    if let Some(current) = goal.session
                        && !sessions.contains(&current)
                    {
                        sessions.push(current);
                    }
                    (goal.id, sessions)
                })
                .filter(|(_, sessions)| !sessions.is_empty())
                .collect::<HashMap<_, _>>()
        })
        .await
        .unwrap_or_default();
        let jobs = crate::team::jobs(daemon);
        let mut sessions = self.lock();
        sessions.goals = read_goals;
        sessions.jobs = jobs
            .iter()
            .filter_map(|job| Some((job.id.clone(), team_session(job)?.to_owned())))
            .collect();
        Self::tell(daemon, &sessions);
    }

    /// `goal` runs `session` now; the ones it ran before stay its own.
    pub(super) async fn goal_session(&self, daemon: &Daemon, goal: &str, session: &str) {
        let kept = {
            let mut sessions = self.lock();
            let known = sessions.goals.entry(goal.to_owned()).or_default();
            if known.last().map(String::as_str) == Some(session) {
                return;
            }
            known.retain(|own| own != session);
            known.push(session.to_owned());
            let extra = known.len().saturating_sub(MAX_GOAL_SESSIONS);
            known.drain(..extra);
            let kept = known.clone();
            Self::tell(daemon, &sessions);
            kept
        };
        let folder = super::Leads::first_folder(daemon);
        let goal = goal.to_owned();
        let _ = tokio::task::spawn_blocking(move || keep(&folder, &goal, &kept)).await;
    }

    /// A task changed: its session is hidden once it has one.
    pub(super) fn job(&self, daemon: &Daemon, job: &TeamJob) {
        let Some(session) = team_session(job) else {
            return;
        };
        let mut sessions = self.lock();
        if sessions.jobs.get(&job.id).map(String::as_str) == Some(session) {
            return;
        }
        sessions.jobs.insert(job.id.clone(), session.to_owned());
        Self::tell(daemon, &sessions);
    }

    pub(super) fn job_removed(&self, daemon: &Daemon, job: &str) {
        let mut sessions = self.lock();
        if sessions.jobs.remove(job).is_some() {
            Self::tell(daemon, &sessions);
        }
    }

    pub(super) fn is_goal_session(&self, session: &str) -> bool {
        self.lock()
            .goals
            .values()
            .any(|own| own.iter().any(|own| own == session))
    }

    /// The goal whose main conversation `session` is or was.
    pub(super) fn goal_of(&self, session: &str) -> Option<String> {
        self.lock()
            .goals
            .iter()
            .find(|(_, own)| own.iter().any(|own| own == session))
            .map(|(goal, _)| goal.clone())
    }

    /// Every session `goal` ran, oldest first.
    pub(super) fn sessions_of(&self, goal: &str) -> Vec<String> {
        self.lock().goals.get(goal).cloned().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

    #[test]
    fn a_goals_sessions_are_kept_across_restarts_and_go_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("leads");
        keep(&folder, "oabc12", &[FIRST.to_owned(), SECOND.to_owned()]);
        assert_eq!(read(&folder, "oabc12"), [FIRST, SECOND]);
        std::fs::write(folder.join("oabc12.sessions"), format!("{FIRST}\n../x\n")).unwrap();
        assert_eq!(
            read(&folder, "oabc12"),
            [FIRST],
            "only session ids are read back"
        );
        keep_only(&folder, &["oxyz99".to_owned()]);
        assert!(read(&folder, "oabc12").is_empty(), "its goal is gone");
        keep(&folder, "../x", &[FIRST.to_owned()]);
        assert!(!dir.path().join("x.sessions").exists());
    }
}
