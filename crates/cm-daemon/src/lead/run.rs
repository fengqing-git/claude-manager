//! One goal's task, from the moment someone opens it (or news wakes it) until it goes idle:
//! it picks a lead and starts the conversation there ([`super::start`]), follows it while it
//! runs ([`super::live`]), moves it to the next lead when that one cannot go on, and waits
//! while no lead can take it (`waiting_lead`).

use std::sync::{Arc, Weak};

use cm_store::TeamGoalRecord;
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::goals::Shown;
use super::live::Next;
use super::start::{Handover, TakeUp};
use super::{Leads, Slot};
use crate::daemon::Daemon;

/// What a goal's task is asked.
pub(crate) enum Command {
    /// Make sure a lead runs it; the sender hears once that is decided.
    Open(Option<oneshot::Sender<()>>),
    /// It was archived: its conversation ends after the turn under way.
    Archive,
    /// News of its tasks waits.
    News,
    /// Members, holds, sign-ins or limits changed: whoever runs it may have to change.
    Recheck,
    /// End now, for good (its team goes).
    End(oneshot::Sender<()>),
}

pub(super) fn spawn(
    daemon: &Arc<Daemon>,
    record: &TeamGoalRecord,
    settled: Option<oneshot::Sender<()>>,
) -> Arc<Slot> {
    let (commands, received) = mpsc::unbounded_channel();
    let slot = Arc::new(Slot {
        goal: record.id.clone(),
        team: record.team.clone(),
        shown: std::sync::Mutex::new(Shown::default()),
        running: std::sync::Mutex::new(None),
        commands,
        done: CancellationToken::new(),
    });
    tokio::spawn(run(
        Arc::downgrade(daemon),
        Arc::clone(&slot),
        received,
        settled.into_iter().collect(),
    ));
    slot
}

async fn run(
    daemon: Weak<Daemon>,
    slot: Arc<Slot>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    mut settled: Vec<oneshot::Sender<()>>,
) {
    let mut handover: Option<Handover> = None;
    loop {
        let may_wake = go(&daemon, &slot, &mut commands, &mut settled, &mut handover).await;
        let Some(strong) = daemon.upgrade() else {
            break;
        };
        strong.leads.tell_running(&strong);
        settle_idle(&strong, &strong.leads, &slot).await;
        // Opened, or woken by news, while it went idle: it goes on.
        let may_wake = may_wake && !strong.shutdown.is_cancelled();
        if strong
            .leads
            .release(&slot, &mut commands, &mut settled, may_wake)
        {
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

/// Runs the goal until it goes idle (true: it may be woken again) or ends for good.
async fn go(
    daemon: &Weak<Daemon>,
    slot: &Arc<Slot>,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    settled: &mut Vec<oneshot::Sender<()>>,
    handover: &mut Option<Handover>,
) -> bool {
    loop {
        let Some(strong) = daemon.upgrade() else {
            return false;
        };
        let outcome = super::start::take_up(&strong, slot, handover.as_ref()).await;
        for reply in settled.drain(..) {
            let _ = reply.send(());
        }
        match outcome {
            TakeUp::Started(started) => {
                drop(strong);
                match super::live::follow(daemon, slot, *started, commands, settled).await {
                    Next::Idle => return true,
                    Next::End => return false,
                    Next::Switch(next) => *handover = Some(next),
                    // Its lead takes it up again once the server lets it.
                    Next::Paused => *handover = None,
                    Next::NotReady { member, stuck } => {
                        let Some(strong) = daemon.upgrade() else {
                            return false;
                        };
                        super::start::not_ready(&strong, slot, &member, stuck).await;
                        drop(strong);
                        if !wait_for_open(commands, settled).await {
                            return false;
                        }
                        *handover = None;
                    }
                }
            }
            TakeUp::Waiting(until) => {
                let tick = strong.leads.timing().tick;
                drop(strong);
                if !wait(commands, settled, until, tick).await {
                    return false;
                }
            }
            TakeUp::Over => return false,
        }
    }
}

/// A goal whose task ended is idle: nothing runs it and nothing waits for a lead for it.
async fn settle_idle(daemon: &Daemon, leads: &Leads, slot: &Slot) {
    let changed = leads
        .change(daemon, &slot.goal, |record| {
            if record.state == "idle" {
                return Err(cm_proto::ApiError::invalid_request("idle already"));
            }
            record.state = "idle".to_owned();
            Ok(())
        })
        .await;
    if changed.is_ok() {
        tracing::info!(goal = slot.goal, "a goal's main conversation is idle");
    }
}

/// Waits until someone opens the goal (`teams.openGoal`): its lead's Claude Code could not get
/// going, and news or a recheck would only start it to stall again. False once it is to end.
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
            Some(Command::News | Command::Recheck) => {}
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
    tick: std::time::Duration,
) -> bool {
    let wake = until
        .map(|until| {
            let left = until.duration_since(Timestamp::now()).as_millis().max(0);
            std::time::Duration::from_millis(u64::try_from(left).unwrap_or(u64::MAX))
        })
        .map_or(tick, |left| left.min(tick));
    tokio::select! {
        command = commands.recv() => match command {
            Some(Command::Open(reply)) => {
                settled.extend(reply);
                true
            }
            Some(Command::News | Command::Recheck) => true,
            Some(Command::Archive) | None => false,
            Some(Command::End(reply)) => {
                let _ = reply.send(());
                false
            }
        },
        () = tokio::time::sleep(wake) => true,
    }
}
