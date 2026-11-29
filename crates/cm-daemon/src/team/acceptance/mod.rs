//! Background acceptance (`docs/delegation.md`〈背景驗收〉): when tasks finish and wait for
//! review (待驗收) while the conversation that handed them out is not open anywhere, the daemon
//! resumes that conversation in the main account without a window (`claude -p --resume`)
//! with the news as one `[Collaboration update]` message, so the main account's Claude merges,
//! tests and accepts or sends back by itself. A conversation an app window shows
//! (`team.watching`) gets the news from the app as before; one open in a terminal or elsewhere
//! waits for whoever has it.
//!
//! One review per conversation at a time and a few per account; news that comes close
//! together goes together; at most 20 background turns per conversation an hour; none while
//! the account's factory is paused or its Linux does not run (a review never starts it).

mod batch;
mod host;
mod look;
mod outcome;
mod plan;
mod run;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{Event, TeamAcceptance, TeamAcceptanceReason, TeamAcceptanceState, TeamJobState};
use jiff::Timestamp;
use tokio::sync::{Notify, broadcast, watch};
use tokio::time::Instant;

pub(crate) use self::host::{DaemonHost, Host};
use self::plan::Hold;
use self::run::Stop;
use super::Team;
use crate::daemon::Daemon;

/// How often waiting news is looked at without anything happening; also how soon a review
/// notices its conversation was opened.
const TICK: Duration = Duration::from_secs(15);
/// How long ending a review for a deleted conversation waits for it: past its grace to stop.
const END_CHECKS: u32 = 120;
const END_CHECK_EVERY: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(crate) struct Acceptance {
    state: Mutex<State>,
    /// Outside the team, so that following news never keeps it alive.
    wake: Arc<Notify>,
}

#[derive(Default)]
struct State {
    /// By conversation, as its tasks name it.
    conversations: HashMap<String, Conversation>,
    /// When each waiting notification was first looked at.
    seen: HashMap<u64, Instant>,
    /// Tasks whose review wakes the main account at once, whatever the review policy says:
    /// their check kept failing.
    urgent: HashSet<String>,
    timing: plan::Timing,
}

#[derive(Default)]
struct Conversation {
    memory: plan::Memory,
    /// Present while a review runs: tells it to stop.
    stop: Option<watch::Sender<Option<Stop>>>,
    leader: Option<InstanceId>,
    /// What clients were told it waits for, if anything.
    hold: Option<Hold>,
    started_at: Option<Timestamp>,
    /// The review running is of a conversation in Claude Desktop's Code tab.
    in_desktop: bool,
}

impl State {
    fn reviews_of(&self, leader: InstanceId) -> usize {
        self.conversations
            .values()
            .filter(|known| known.stop.is_some() && known.leader == Some(leader))
            .count()
    }
}

/// Starts reviewing in the background for the daemon's accounts; once, after the stored tasks
/// were read.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let host: Arc<dyn Host> = Arc::new(DaemonHost::new(Arc::downgrade(daemon)));
    daemon.team.start_reviews(host);
}

/// A `team.acceptance` with nothing but who, where and how it stands.
fn told(leader: InstanceId, conversation: &str, state: TeamAcceptanceState) -> TeamAcceptance {
    TeamAcceptance {
        leader,
        conversation: conversation.to_owned(),
        state,
        jobs: Vec::new(),
        started_at: None,
        ended_at: None,
        reason: None,
        note: None,
        worked_seconds: None,
        tokens: None,
    }
}

impl Team {
    fn acceptance(&self) -> MutexGuard<'_, State> {
        self.acceptance
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The main account whose background review writes to the conversation now.
    pub(crate) fn reviewing(&self, conversation: &str) -> Option<InstanceId> {
        self.acceptance()
            .conversations
            .iter()
            .find(|(id, known)| known.stop.is_some() && id.eq_ignore_ascii_case(conversation))
            .and_then(|(_, known)| known.leader)
    }

    /// Ends the conversation's background review, as deleting the conversation does once the
    /// person agreed to end what has it open; true once none runs.
    pub(crate) async fn end_review(&self, conversation: &str) -> bool {
        {
            let state = self.acceptance();
            let running = state
                .conversations
                .iter()
                .find(|(id, known)| known.stop.is_some() && id.eq_ignore_ascii_case(conversation));
            if let Some((_, known)) = running
                && let Some(stop) = &known.stop
            {
                stop.send_if_modified(|wish| {
                    let is_new = wish.is_none();
                    wish.get_or_insert(Stop::Ended);
                    is_new
                });
            }
        }
        for _ in 0..END_CHECKS {
            if self.reviewing(conversation).is_none() {
                return true;
            }
            tokio::time::sleep(END_CHECK_EVERY).await;
        }
        false
    }

    /// Follows waiting news until the daemon stops.
    pub(crate) fn start_reviews(self: &Arc<Self>, host: Arc<dyn Host>) {
        let events = self.events.subscribe();
        let wake = Arc::clone(&self.acceptance.wake);
        tokio::spawn(follow_news(Arc::downgrade(self), host, events, wake));
    }

    fn wake_reviews(&self) {
        self.acceptance.wake.notify_one();
    }

    /// The task's review wakes the main account at once ("needs you").
    pub(super) fn needs_you(&self, job: &str) {
        self.acceptance().urgent.insert(job.to_owned());
        self.wake_reviews();
    }

    #[cfg(all(test, unix))]
    pub(super) fn is_needed(&self, job: &str) -> bool {
        self.acceptance().urgent.contains(job)
    }

    /// Tells clients what the conversation's news waits for, once.
    fn hold(&self, leader: InstanceId, conversation: &str, jobs: Vec<String>, hold: Hold) {
        {
            let mut state = self.acceptance();
            let known = state
                .conversations
                .entry(conversation.to_owned())
                .or_default();
            if known.hold == Some(hold) {
                return;
            }
            known.hold = Some(hold);
        }
        tracing::info!(%leader, conversation, hold = ?hold, "background review of a conversation waits");
        let mut acceptance = told(leader, conversation, TeamAcceptanceState::Held);
        acceptance.jobs = jobs;
        acceptance.reason = hold.reason();
        acceptance.note = Some(hold.note().to_owned());
        self.set_acceptance(acceptance);
    }

    /// The conversation no longer waits for what clients were told, when `applies` to it.
    fn unhold(&self, conversation: &str, applies: impl Fn(Hold) -> bool) {
        {
            let mut state = self.acceptance();
            let Some(known) = state.conversations.get_mut(conversation) else {
                return;
            };
            if !known.hold.is_some_and(&applies) {
                return;
            }
            known.hold = None;
        }
        let cleared = {
            let mut acceptances = self
                .acceptances
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if acceptances
                .get(conversation)
                .is_some_and(|told| told.state == TeamAcceptanceState::Held)
            {
                acceptances.remove(conversation)
            } else {
                None
            }
        };
        // Clients drop the hold they were told of without asking again.
        if let Some(mut told) = cleared {
            told.state = TeamAcceptanceState::Cleared;
            told.reason = None;
            told.note = None;
            self.events.publish(Event::TeamAcceptance(Box::new(told)));
        }
        tracing::debug!(
            conversation,
            "background review of a conversation no longer waits"
        );
    }

    /// Tells running reviews to stop; with `Handover`, only those whose conversation a window
    /// shows now.
    fn stop_reviews(&self, why: Stop) {
        let state = self.acceptance();
        for (conversation, known) in &state.conversations {
            let Some(stop) = &known.stop else {
                continue;
            };
            if why == Stop::Handover && !self.is_watched(conversation) {
                continue;
            }
            let is_new = stop.send_if_modified(|wish| {
                let is_new = wish.is_none();
                wish.get_or_insert(why);
                is_new
            });
            if is_new && why == Stop::Handover {
                tracing::info!(
                    conversation,
                    "a background review hands its conversation to the window that opened it"
                );
            }
        }
    }

    /// `leader`'s Claude Desktop is opening: a review of one of its conversations stops at
    /// once, as for a window, so that its Code tab never writes beside it.
    pub(crate) fn desktop_opening(&self, leader: InstanceId) {
        self.stop_desktop_reviews(|account| account == leader);
        self.wake_reviews();
    }

    /// Tells running reviews of conversations in Claude Desktop to stop while their main
    /// account's Claude Desktop is open.
    fn stop_reviews_in_desktop(&self, host: &dyn Host) {
        self.stop_desktop_reviews(|leader| host.is_desktop_open(leader));
    }

    fn stop_desktop_reviews(&self, is_open: impl Fn(InstanceId) -> bool) {
        let state = self.acceptance();
        for (conversation, known) in &state.conversations {
            let (Some(stop), Some(leader)) = (&known.stop, known.leader) else {
                continue;
            };
            if !known.in_desktop || !is_open(leader) {
                continue;
            }
            let is_new = stop.send_if_modified(|wish| {
                let is_new = wish.is_none();
                wish.get_or_insert(Stop::Handover);
                is_new
            });
            if is_new {
                tracing::info!(
                    %leader,
                    conversation,
                    "a background review hands its conversation to Claude Desktop, which opened"
                );
            }
        }
    }

    #[cfg(all(test, unix))]
    fn set_review_timing(&self, timing: plan::Timing) {
        self.acceptance().timing = timing;
    }
}

impl Hold {
    /// Why it holds, for clients to word.
    fn reason(self) -> Option<TeamAcceptanceReason> {
        match self {
            Self::FactoryPaused => Some(TeamAcceptanceReason::FactoryPaused),
            Self::AccountStopped => Some(TeamAcceptanceReason::MainAccountStopped),
            Self::LoopGuard => Some(TeamAcceptanceReason::LoopGuard),
            Self::OpenElsewhere => Some(TeamAcceptanceReason::ConversationOpen),
            Self::InDesktop => Some(TeamAcceptanceReason::ConversationInDesktop),
            Self::CollaborationOff => None,
        }
    }

    /// Why it holds, as `TeamAcceptance::note` says it.
    fn note(self) -> &'static str {
        match self {
            Self::FactoryPaused => "The factory is paused.",
            Self::CollaborationOff => "The main account cannot use the team tools now.",
            Self::AccountStopped => "Waiting for the main account to start.",
            Self::LoopGuard => {
                "20 background turns this hour; the rest waits for the person to open the \
                 conversation."
            }
            Self::OpenElsewhere => "The conversation is open elsewhere; its news waits there.",
            Self::InDesktop => {
                "The conversation is in Claude Desktop, which is open: it takes its news with \
                 its next team call, and is reviewed in the background once Claude Desktop \
                 closes."
            }
        }
    }
}

async fn follow_news(
    team: Weak<Team>,
    host: Arc<dyn Host>,
    mut events: broadcast::Receiver<Event>,
    wake: Arc<Notify>,
) {
    // Tasks marked high-risk keep their mark across restarts.
    if let Some(team) = team.upgrade() {
        team.recall_risks().await;
    }
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut due: Option<Instant> = None;
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(Event::DaemonStopping) => break,
                Ok(Event::TeamNotifications(_) | Event::InstanceStatus(_) | Event::TeamChanged(_))
                | Err(broadcast::error::RecvError::Lagged(_)) => {}
                // Its notification comes just before a task's state says it waits for review.
                Ok(Event::TeamJob(job)) if job.state == TeamJobState::Review => {}
                Ok(_) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            },
            () = wake.notified() => {}
            _ = tick.tick() => {}
            () = until(due) => {}
        }
        let Some(team) = team.upgrade() else {
            return;
        };
        due = team.look(&host).await;
    }
    if let Some(team) = team.upgrade() {
        team.stop_reviews(Stop::Shutdown);
    }
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}
