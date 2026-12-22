//! Which worktree a running session's directory is in, as `worktree/worktreeSession.ts`
//! follows it: the plugin reports directories, the bridge says what each one is
//! (`worktree_status`). A slow shared folder may keep the bridge from answering in time: it is
//! asked again after [`RETRY_MS`], and meanwhile a session launched with `--worktree` counts as
//! in the worktree its directory names. The first row that says the conversation started in a
//! worktree goes out once.

use std::time::Duration;

use cm_chat::conversation::{Fact, SessionWorktree};
use cm_chat::wire;
use cm_proto::chat::WorktreeChange;
use cm_proto::chat::desktop::DesktopWorktreeBase;
use tokio::time::Instant;

use super::launch::is_worktree_name;
use super::runner::config::{WorktreeBase, WorktreeLaunch};
use super::worktree_paths::{guest_folder, guest_path, is_in, launched_worktree};
use super::worktree_start::StartRow;

/// `STATUS_RETRY_MS`.
const RETRY_MS: [u64; 6] = [2000, 5000, 10_000, 20_000, 40_000, 60_000];
/// `ANSWER_TIMEOUT_MS`: how long one question waits for its answer.
const ANSWER_WAIT: Duration = Duration::from_secs(30);

struct Pending {
    path: String,
    attempt: usize,
    due: Instant,
    request: Option<String>,
}

pub(crate) struct WorktreeFollow {
    /// The tab's folder as Linux names it; none when it has no Linux name.
    folder: Option<String>,
    host_cwd: String,
    launch: Option<WorktreeLaunch>,
    current: Option<(SessionWorktree, bool)>,
    pending: Option<Pending>,
    has_announced: bool,
    /// The worktree it started in when `claude` chose the name, until it is taken.
    made: Option<SessionWorktree>,
    start: StartRow,
    facts: Vec<Fact>,
}

impl WorktreeFollow {
    pub(crate) fn new(host_cwd: &str, launch: Option<WorktreeLaunch>) -> Self {
        Self {
            folder: guest_folder(host_cwd),
            host_cwd: host_cwd.to_owned(),
            launch,
            current: None,
            pending: None,
            has_announced: false,
            made: None,
            start: StartRow::default(),
            facts: Vec::new(),
        }
    }

    /// Whether to ask the bridge for the repository's default branch, once: a conversation
    /// launched in a worktree says it in the row that it started there.
    pub(crate) fn wants_repo(&self) -> bool {
        self.launch.is_some() && !self.has_announced && self.start.wants_repo()
    }

    pub(crate) fn asked_repo(&mut self, request_id: String, now: Instant) {
        self.start.asked_repo(request_id, now);
    }

    /// The bridge's `repo_info`, or a failure (no branch), for question `request_id`.
    pub(crate) fn repo_answered(&mut self, request_id: &str, default_branch: Option<&str>) {
        if let Some(fact) = self.start.answered(request_id, default_branch) {
            self.facts.push(fact);
        }
    }

    /// The worktree the session is in now, by name.
    pub(crate) fn name(&self) -> Option<String> {
        self.current
            .as_ref()
            .map(|(worktree, _)| worktree.name.clone())
    }

    /// How a `claude` that starts this conversation again without resuming it launches: in the
    /// same managed worktree, or as the first one launched (`launchForSession`).
    pub(crate) fn launch_again(&self) -> Option<WorktreeLaunch> {
        match &self.current {
            Some((worktree, _)) => is_worktree_name(&worktree.name).then(|| WorktreeLaunch {
                name: Some(worktree.name.clone()),
                is_existing: true,
                ..WorktreeLaunch::default()
            }),
            None if !self.has_announced => self.launch.clone(),
            None => None,
        }
    }

    /// The worktree `claude` made and named itself, once that is known; told once.
    pub(crate) fn take_made(&mut self) -> Option<SessionWorktree> {
        self.made.take()
    }

    /// The plugin reported the session's directory.
    pub(crate) fn reported(&mut self, reported: &str, now: Instant) {
        let cwd = guest_path(reported, &self.host_cwd).unwrap_or_else(|| reported.to_owned());
        let own = self
            .folder
            .as_deref()
            .and_then(|folder| guest_path(folder, &self.host_cwd));
        if own.as_deref() == Some(cwd.as_str()) {
            self.pending = None;
            self.settle(None);
            return;
        }
        if self
            .current
            .as_ref()
            .is_some_and(|(worktree, is_guessed)| !is_guessed && is_in(&cwd, &worktree.path))
        {
            return;
        }
        self.pending = Some(Pending {
            path: cwd,
            attempt: 0,
            due: now,
            request: None,
        });
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        let asked = self.pending.as_ref().map(|pending| pending.due);
        match (asked, self.start.due()) {
            (Some(asked), Some(start)) => Some(asked.min(start)),
            (asked, start) => asked.or(start),
        }
    }

    /// At [`WorktreeFollow::due`]: the path to ask about now, if any; a question that went
    /// unanswered is guessed at the first time, and asked again later.
    pub(crate) fn next(&mut self, now: Instant) -> Option<String> {
        if let Some(fact) = self.start.expire(now) {
            self.facts.push(fact);
        }
        let pending = self.pending.as_mut().filter(|pending| pending.due <= now)?;
        if pending.request.take().is_none() {
            return Some(pending.path.clone());
        }
        let (path, attempt) = (pending.path.clone(), pending.attempt);
        match RETRY_MS.get(attempt) {
            Some(delay) => {
                pending.attempt += 1;
                pending.due = now + Duration::from_millis(*delay);
            }
            None => self.pending = None,
        }
        if attempt == 0 {
            self.guess(&path);
        }
        None
    }

    pub(crate) fn asked(&mut self, request_id: String, now: Instant) {
        if let Some(pending) = &mut self.pending {
            pending.request = Some(request_id);
            pending.due = now + ANSWER_WAIT;
        }
    }

    /// The bridge's `worktree_status`; anything but the answer to the newest question is stale.
    pub(crate) fn answered(&mut self, request_id: &str, worktree: Option<&wire::SessionWorktree>) {
        let is_newest = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.request.as_deref() == Some(request_id));
        if !is_newest {
            return;
        }
        self.pending = None;
        let Some(worktree) = worktree else {
            self.settle(None);
            return;
        };
        let found = SessionWorktree {
            path: worktree.path.clone(),
            name: worktree.name.clone(),
            branch: worktree.branch.clone(),
        };
        self.settle(Some((found.clone(), false)));
        if worktree.is_managed {
            self.announce(&found);
        }
    }

    /// What the engine is to hear, in order.
    pub(crate) fn take_facts(&mut self) -> Vec<Fact> {
        std::mem::take(&mut self.facts)
    }

    fn settle(&mut self, worktree: Option<(SessionWorktree, bool)>) {
        let fact = Fact::Worktree(worktree.as_ref().map(|(worktree, _)| worktree.clone()));
        self.current = worktree;
        self.facts.push(fact);
    }

    /// No answer in time: only a session launched with `--worktree` is taken for in the one its
    /// directory names; a tab that shows no worktree never removes one.
    fn guess(&mut self, cwd: &str) {
        let found = self
            .launch
            .as_ref()
            .zip(self.folder.as_deref())
            .and_then(|(launch, folder)| launched_worktree(cwd, folder, launch.name.as_deref()));
        let Some((path, name)) = found else {
            self.settle(None);
            return;
        };
        let worktree = SessionWorktree {
            path,
            name,
            branch: None,
        };
        self.settle(Some((worktree.clone(), true)));
        self.announce(&worktree);
    }

    fn announce(&mut self, worktree: &SessionWorktree) {
        let Some(launch) = &self.launch else {
            return;
        };
        if self.has_announced {
            return;
        }
        self.has_announced = true;
        if launch.name.is_none() && is_worktree_name(&worktree.name) {
            self.made = Some(worktree.clone());
        }
        let (change, base) = if launch.is_existing {
            (WorktreeChange::Opened, None)
        } else {
            let base = match launch.base {
                WorktreeBase::Fresh => DesktopWorktreeBase::Fresh,
                WorktreeBase::Head => DesktopWorktreeBase::Head,
            };
            (WorktreeChange::Created, Some(base))
        };
        let fact = Fact::StartedInWorktree {
            change,
            name: worktree.name.clone(),
            branch: worktree.branch.clone(),
            base,
            default_branch: None,
        };
        if let Some(fact) = self.start.announce(fact) {
            self.facts.push(fact);
        }
    }
}

#[cfg(test)]
#[path = "worktree_tests.rs"]
mod tests;
