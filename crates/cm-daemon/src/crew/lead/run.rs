//! One goal's task, from the moment someone opens it (or news wakes it) until it goes idle:
//! it picks a lead and starts the conversation there ([`super::start`]), follows it while it
//! runs ([`super::live`]), moves it to the next lead when that one cannot go on, and waits
//! while no lead can take it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_proto::{CrewGoalDelay, CrewGoalDelayReason, CrewGoalState};
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot};

use super::live::Next;
use super::pending::{self, Handover, Stood};
use super::pick::named;
use super::start::TakeUp;
use super::{By, Leads, Slot, files};
use crate::crew::lead_port::{LeadGoal, LeadUpdate};

/// What a goal's task is asked.
pub(super) enum Command {
    /// Make sure a lead runs it; the sender hears once that is decided.
    Open(Option<oneshot::Sender<()>>),
    /// It was archived: its conversation ends after the turn under way.
    Archive,
    /// News of its tasks waits.
    News,
    /// Interrupt the turn under way, if any.
    Interrupt(oneshot::Sender<()>),
    /// Members, holds, sign-ins, limits or the pause changed: whoever runs it may have to
    /// change.
    Recheck,
    /// End now, for good.
    End(oneshot::Sender<()>),
    /// The person asked for a new conversation: what waits says so. An `Open` follows.
    Anew,
    /// How large the record of `session` is, as read meanwhile.
    Measured { session: String, bytes: u64 },
}

pub(super) fn spawn(
    leads: Arc<Leads>,
    goal: &LeadGoal,
    settled: Option<oneshot::Sender<()>>,
    by: By,
) -> Arc<Slot> {
    let (commands, received) = mpsc::unbounded_channel();
    let slot = Slot::new(goal, commands);
    slot.is_persons.store(by == By::Person, Ordering::SeqCst);
    tokio::spawn(run(
        leads,
        Arc::clone(&slot),
        received,
        settled.into_iter().collect(),
    ));
    slot
}

async fn run(
    leads: Arc<Leads>,
    slot: Arc<Slot>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    mut settled: Vec<oneshot::Sender<()>>,
) {
    // A change of leads under way when an earlier daemon stopped goes on.
    let mut handover = leads.pending(&slot.goal).await.handover;
    loop {
        let may_wake = leads
            .go(&slot, &mut commands, &mut settled, &mut handover)
            .await;
        let is_stopping = leads.is_stopping.load(Ordering::SeqCst)
            || leads
                .daemon
                .upgrade()
                .is_none_or(|daemon| daemon.shutdown.is_cancelled());
        // One that waits for a lead, or changes leads, as the daemon stops goes on once it
        // starts.
        let is_waiting = handover.is_some() || super::lock(&slot.waiting).is_some();
        if !(is_stopping && is_waiting) {
            leads.settle_idle(&slot).await;
        }
        // Opened, or woken by news, while it went idle: it goes on.
        let may_wake = may_wake && !is_stopping;
        if leads.release(&slot, &mut commands, &mut settled, may_wake) {
            handover = None;
            continue;
        }
        break;
    }
    for reply in settled.drain(..) {
        let _ = reply.send(());
    }
    slot.done.cancel();
}

impl Leads {
    /// Runs the goal until it goes idle (true: it may be woken again) or ends for good.
    async fn go(
        &self,
        slot: &Arc<Slot>,
        commands: &mut mpsc::UnboundedReceiver<Command>,
        settled: &mut Vec<oneshot::Sender<()>>,
        handover: &mut Option<Handover>,
    ) -> bool {
        loop {
            let Some(daemon) = self.daemon.upgrade() else {
                return false;
            };
            let outcome = self.take_up(&daemon, slot, handover.as_ref()).await;
            drop(daemon);
            for reply in settled.drain(..) {
                let _ = reply.send(());
            }
            match outcome {
                TakeUp::Started(started) => {
                    *handover = None;
                    slot.persons_is_over();
                    match super::live::follow(self, slot, *started, commands, settled).await {
                        Next::Idle => return true,
                        Next::End => return false,
                        Next::Switch(next) => {
                            self.keep_stood(&slot.goal, Stood::Waiting, Some(next.clone()))
                                .await;
                            if !self.core.is_paused() {
                                self.update(&slot.goal, changing_hands(&next)).await;
                            }
                            *handover = Some(next);
                        }
                        // The same lead, at once.
                        Next::Again(again) => {
                            if again.is_some() {
                                self.keep_stood(&slot.goal, Stood::Waiting, again.clone())
                                    .await;
                            }
                            *handover = again;
                        }
                        Next::NotReady {
                            lead,
                            stuck,
                            session,
                        } => {
                            // One too large to ever get going on is left at once.
                            if self
                                .leave_too_large(&slot.goal, lead.account, &session)
                                .await
                            {
                                continue;
                            }
                            self.wait_not_ready(slot, &lead, stuck).await;
                            if !wait_for_open(commands, settled).await {
                                return false;
                            }
                        }
                    }
                }
                TakeUp::Waiting(until) => {
                    let tick = self.timing().tick;
                    if !wait(commands, settled, until, tick).await {
                        return false;
                    }
                }
                TakeUp::Over => return false,
            }
        }
    }

    /// A goal whose task ended is idle: nothing runs it and nothing waits for a lead for it.
    async fn settle_idle(&self, slot: &Slot) {
        slot.set_running(None);
        *super::lock(&slot.waiting) = None;
        self.change_pending(&slot.goal, |pending| {
            pending.stood = None;
            pending.handover = None;
        })
        .await;
        if self.core.goal(&slot.goal).is_none() {
            return;
        }
        self.update(&slot.goal, idle()).await;
        self.tell_waiting(&slot.goal, &[]).await;
        tracing::info!(goal = slot.goal, "a goal's main conversation is idle");
    }

    /// `goal`'s first message, while it waits, and what else does.
    pub(super) async fn kept(&self, goal: &str) -> (Option<String>, pending::Pending) {
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        tokio::task::spawn_blocking(move || {
            (files::first(&folder, &goal), pending::read(&folder, &goal))
        })
        .await
        .unwrap_or_default()
    }

    /// What waits for `goal`.
    pub(super) async fn pending(&self, goal: &str) -> pending::Pending {
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        tokio::task::spawn_blocking(move || pending::read(&folder, &goal))
            .await
            .unwrap_or_default()
    }

    /// Changes what waits for `goal`.
    pub(super) async fn change_pending(
        &self,
        goal: &str,
        edit: impl FnOnce(&mut pending::Pending) + Send + 'static,
    ) {
        let _writing = self.writing.lock().await;
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        let _ = tokio::task::spawn_blocking(move || pending::change(&folder, &goal, edit)).await;
    }

    /// Keeps how the goal stands, for a daemon that starts again.
    pub(super) async fn keep_stood(&self, goal: &str, stood: Stood, handover: Option<Handover>) {
        self.change_pending(goal, move |pending| {
            pending.stood = Some(stood);
            pending.handover = handover;
        })
        .await;
    }
}

/// How a goal nothing runs stands.
pub(super) fn idle() -> LeadUpdate {
    LeadUpdate {
        state: Some(CrewGoalState::Idle),
        waiting: Some(None),
        ..not_running()
    }
}

/// The goal starts on another lead, for the reason it left the last.
pub(super) fn handover_delay(handover: &Handover) -> CrewGoalDelay {
    CrewGoalDelay {
        reason: CrewGoalDelayReason::Handover,
        since: Timestamp::now(),
        worker: handover
            .from
            .as_ref()
            .map(|from| named(from.account, from.name.clone())),
        cause: handover.cause,
    }
}

fn changing_hands(handover: &Handover) -> LeadUpdate {
    LeadUpdate {
        state: Some(CrewGoalState::Starting),
        waiting: Some(None),
        delay: Some(Some(handover_delay(handover))),
        ..LeadUpdate::default()
    }
}

/// Nowhere to watch it.
pub(super) fn not_running() -> LeadUpdate {
    LeadUpdate {
        delay: Some(None),
        chat: Some(None),
        host: Some(None),
        menu_since: Some(None),
        ..LeadUpdate::default()
    }
}

/// Waits until someone opens the goal: its lead's Claude Code could not get going, and news or
/// a recheck would only start it to stall again. False once it is to end.
async fn wait_for_open(
    commands: &mut mpsc::UnboundedReceiver<Command>,
    settled: &mut Vec<oneshot::Sender<()>>,
) -> bool {
    loop {
        match commands.recv().await {
            Some(Command::Open(reply)) => {
                settled.extend(reply);
                return true;
            }
            Some(
                Command::News
                | Command::Recheck
                | Command::Interrupt(_)
                | Command::Anew
                | Command::Measured { .. },
            ) => {}
            Some(Command::Archive) | None => return false,
            Some(Command::End(reply)) => {
                let _ = reply.send(());
                return false;
            }
        }
    }
}

/// Waits while no lead can take the goal: until someone opens it, news comes, something
/// changes, `until` comes or a tick passed. False once it is to end.
async fn wait(
    commands: &mut mpsc::UnboundedReceiver<Command>,
    settled: &mut Vec<oneshot::Sender<()>>,
    until: Option<Timestamp>,
    tick: Duration,
) -> bool {
    let wake = until
        .map(|until| {
            let left = until.duration_since(Timestamp::now()).as_millis().max(0);
            Duration::from_millis(u64::try_from(left).unwrap_or(u64::MAX))
        })
        .map_or(tick, |left| left.min(tick));
    let due = tokio::time::Instant::now() + wake;
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Open(reply)) => {
                    settled.extend(reply);
                    return true;
                }
                Some(Command::News | Command::Recheck) => return true,
                Some(Command::Interrupt(_) | Command::Anew | Command::Measured { .. }) => {}
                Some(Command::Archive) | None => return false,
                Some(Command::End(reply)) => {
                    let _ = reply.send(());
                    return false;
                }
            },
            () = tokio::time::sleep_until(due) => return true,
        }
    }
}
