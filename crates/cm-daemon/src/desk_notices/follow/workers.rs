//! The workers of 協作's projects that cannot work, followed for their cards. Only one that
//! could and cannot any more is news.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    CrewProblem, CrewProject, CrewWorker, CrewWorkerState, DeskNoticeEnd, TeamMemberRef,
};
use jiff::Timestamp;
use tokio::time::Instant;

use crate::desk_notices::NoticeWindow;
use crate::desk_notices::card::Owner;
use crate::desk_notices::crew;

/// One whose tasks only try again counts as one that cannot work for this long: a try that
/// comes to nothing says so sooner.
const TRIED_FOR: Duration = Duration::from_secs(2 * 60);

/// What holds one that cannot work.
struct Down {
    problem: CrewProblem,
    /// The id of its card, whether or not that stands.
    card: String,
    /// Since when its tasks only try again.
    tried: Option<Instant>,
}

pub(super) struct Follower {
    window: Arc<NoticeWindow>,
    /// The workers as they were told last.
    last: Vec<CrewWorker>,
    /// How each stood at the last look.
    known: HashMap<TeamMemberRef, Option<Down>>,
}

impl Follower {
    pub(super) fn new(window: Arc<NoticeWindow>) -> Self {
        Self {
            window,
            last: Vec::new(),
            known: HashMap::new(),
        }
    }

    /// `workers` are all there are now.
    pub(super) fn told(&mut self, workers: Vec<CrewWorker>) {
        self.last = workers;
    }

    /// Looks at them all again. `down`: those that cannot work, or only try again.
    pub(super) fn look(&mut self, projects: &[CrewProject], down: &HashSet<TeamMemberRef>) {
        let now = Instant::now();
        let mut before = std::mem::take(&mut self.known);
        for worker in &self.last {
            let is_member = crew::has_member(projects, &worker.worker);
            if !is_member {
                let owner = Owner::Worker(worker.worker.key());
                self.window.clear(&owner, DeskNoticeEnd::Over);
            }
            let stood = before.remove(&worker.worker);
            let held = match held_by(worker) {
                Some(problem) => Some(self.cannot_work(worker, problem, stood, is_member)),
                None => stood
                    .flatten()
                    .and_then(|held| self.may_work(worker, held, down, now)),
            };
            self.known.insert(worker.worker.clone(), held);
        }
        // These are no longer on this computer.
        for (worker, held) in before {
            if let Some(held) = held {
                self.over(&worker, &held);
            }
        }
    }

    /// How it stood first is no news, nor is what holds it still. A card of the same trouble
    /// that a project's inbox has is this one's too: it stays while the inbox, during a try,
    /// says nothing.
    fn cannot_work(
        &self,
        worker: &CrewWorker,
        problem: CrewProblem,
        stood: Option<Option<Down>>,
        is_member: bool,
    ) -> Down {
        let card = crew::trouble(
            &worker.worker,
            &worker.name,
            problem,
            worker.detail.as_deref(),
            Timestamp::now(),
        );
        let id = card.notice.id.clone();
        let owner = Owner::Worker(worker.worker.key());
        let is_news = stood.is_some_and(|held| held.is_none_or(|held| held.problem != problem));
        if is_member && (is_news || self.window.has(&owner) || self.window.stands(&id)) {
            self.window.set(&owner, vec![card], |_| DeskNoticeEnd::Over);
        }
        Down {
            problem,
            card: id,
            tried: None,
        }
    }

    /// Nothing says any more that `held` keeps it from working: that is over, unless its tasks
    /// have only begun to try again.
    fn may_work(
        &self,
        worker: &CrewWorker,
        held: Down,
        down: &HashSet<TeamMemberRef>,
        now: Instant,
    ) -> Option<Down> {
        let since = held.tried.unwrap_or(now);
        if down.contains(&worker.worker) && now < since + TRIED_FOR {
            return Some(Down {
                tried: Some(since),
                ..held
            });
        }
        self.over(&worker.worker, &held);
        None
    }

    /// Should the same come again, it is news.
    fn over(&self, worker: &TeamMemberRef, held: &Down) {
        let owner = Owner::Worker(worker.key());
        self.window.change(|stack, at| {
            stack.set(&owner, Vec::new(), |_| DeskNoticeEnd::Over, at.now);
            stack.forget_over(|id| id == held.card);
        });
    }

    /// When a try has gone on for long enough to be looked at again.
    pub(super) fn next_look(&self) -> Option<Instant> {
        let tried = self.known.values().flatten().filter_map(|held| held.tried);
        tried.min().map(|since| since + TRIED_FOR)
    }

    /// Whether the card `id` is of a trouble that is known to be over. Nothing is before the
    /// workers were told of once.
    pub(super) fn is_over(&self, id: &str) -> bool {
        let mut held = self.known.values().flatten();
        !self.known.is_empty() && held.all(|held| held.card != id)
    }
}

fn held_by(worker: &CrewWorker) -> Option<CrewProblem> {
    worker
        .problem
        .filter(|_| worker.state == CrewWorkerState::Unavailable)
}

#[cfg(test)]
#[path = "workers_tests.rs"]
mod tests;
