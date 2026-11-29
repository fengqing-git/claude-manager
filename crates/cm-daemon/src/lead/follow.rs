//! What the goals follow for as long as the daemon runs: at start, goals an earlier daemon
//! ran are idle (their programs ended with it) and goals that waited for a lead wait again;
//! then the tasks' news, which wakes idle goals as the review policy says; the teams, holds,
//! sign-ins and usage, which may change who leads; and the teams' tasks, whose sessions are
//! hidden.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use cm_proto::{Event, TeamNotification, TeamRisk};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use super::{Leads, news};
use crate::daemon::Daemon;

/// Before the teams' tasks are recovered or reviewed: which sessions are the teams', and the
/// gate of 監工's tools, which both ask.
pub(crate) async fn prepare(daemon: &Arc<Daemon>) {
    daemon.leads.owned.reload(daemon).await;
    daemon
        .team
        .bind_leads(Arc::clone(&daemon.leads) as Arc<dyn crate::team::LeadGate>);
}

pub(crate) async fn follow(daemon: &Arc<Daemon>) {
    // The tasks recovered since `prepare` are hidden too, before clients can ask for any list.
    daemon.leads.owned.reload(daemon).await;
    let weak = Arc::downgrade(daemon);
    let shutdown = daemon.shutdown.child_token();
    let mut events = daemon.events.subscribe();
    let (_, mut server_word) = daemon.chat.surroundings.switch.changes();
    tokio::spawn(async move {
        start(&weak).await;
        // Looked over every tick however busy the events are.
        let mut ticked = Instant::now();
        let mut is_following_word = true;
        loop {
            let tick = match weak.upgrade() {
                Some(daemon) => daemon.leads.timing().tick,
                None => return,
            };
            let event = tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => Some(event),
                changed = server_word.changed(), if is_following_word => {
                    is_following_word = changed.is_ok();
                    if is_following_word && let Some(daemon) = weak.upgrade() {
                        tracing::info!(is_paused = super::engine_paused(&daemon).is_some(), "the server's word on the chat engine changed; the goals look again");
                        recheck(&daemon.leads);
                    }
                    continue;
                }
                () = tokio::time::sleep_until(ticked + tick) => None,
            };
            if event.is_none() {
                ticked = Instant::now();
            }
            let Some(daemon) = weak.upgrade() else {
                return;
            };
            match event {
                Some(Ok(event)) => heard(&daemon, event).await,
                Some(Err(RecvError::Lagged(_))) => {
                    daemon.leads.owned.reload(&daemon).await;
                    recheck(&daemon.leads);
                }
                Some(Err(RecvError::Closed)) => return,
                None => {
                    recheck(&daemon.leads);
                    let notes = super::waiting_news(&daemon).await;
                    news_came(&daemon, &notes).await;
                }
            }
        }
    });
}

async fn start(daemon: &Weak<Daemon>) {
    let Some(daemon) = daemon.upgrade() else {
        return;
    };
    for host in daemon.chat_hosts.team_hosts().await {
        daemon.chat_hosts.remove(&host).await;
    }
    let goals = match daemon.store.call(|store| store.all_team_goals()).await {
        Ok(goals) => goals,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read the teams' goals");
            Vec::new()
        }
    };
    let folder = Leads::first_folder(&daemon);
    let ids: Vec<String> = goals.iter().map(|goal| goal.id.clone()).collect();
    let _ = tokio::task::spawn_blocking(move || {
        super::first::keep_only(&folder, &ids);
        super::owned::keep_only(&folder, &ids);
        super::pending::keep_only(&folder, &ids);
    })
    .await;
    for goal in goals {
        match goal.state.as_str() {
            "starting" | "running" => {
                let _ = daemon
                    .leads
                    .change(&daemon, &goal.id, |record| {
                        record.state = "idle".to_owned();
                        Ok(())
                    })
                    .await;
            }
            "waiting_lead" if !goal.is_archived => {
                daemon.leads.ensure_slot(&daemon, &goal, None);
            }
            _ => {}
        }
    }
    let notes = super::waiting_news(&daemon).await;
    news_came(&daemon, &notes).await;
}

fn recheck(leads: &Leads) {
    for slot in leads.slots().values() {
        slot.send(super::Command::Recheck);
    }
}

async fn heard(daemon: &Arc<Daemon>, event: Event) {
    let leads = &daemon.leads;
    match event {
        Event::TeamNotifications(notes) => news_came(daemon, &notes).await,
        Event::TeamJob(job) => leads.owned.job(daemon, &job),
        Event::TeamJobRemoved(removed) => leads.owned.job_removed(daemon, &removed.id),
        Event::TeamsRemoved(_) => leads.owned.reload(daemon).await,
        Event::InstanceStatus(change) => {
            if change.status.signed_in_as.is_some() && !change.status.sign_in_ended {
                leads.book.forget_signed_out(change.instance);
            }
            recheck(leads);
        }
        Event::TeamsChanged(_) | Event::TeamsWorkers(_) | Event::TeamQuota(_) => recheck(leads),
        _ => {}
    }
}

/// Tells each goal its news: a goal that runs or waits takes it in itself; an idle one is
/// woken when the team's review policy says so.
async fn news_came(daemon: &Arc<Daemon>, notes: &[TeamNotification]) {
    let leads = &daemon.leads;
    let mut by_goal: HashMap<String, Vec<TeamNotification>> = HashMap::new();
    for note in notes {
        let Some(goal) = note
            .conversation
            .as_deref()
            .and_then(|session| leads.owned.goal_of(session))
        else {
            continue;
        };
        by_goal.entry(goal).or_default().push(note.clone());
    }
    if by_goal.is_empty() {
        return;
    }
    let risky: HashSet<String> = crate::team::jobs(daemon)
        .into_iter()
        .filter(|job| job.risk == TeamRisk::High)
        .map(|job| job.id)
        .collect();
    for (goal, notes) in by_goal {
        if let Some(slot) = leads.slot(&goal) {
            slot.send(super::Command::News);
            continue;
        }
        if !leads.guard.allows(&goal, Instant::now()) {
            continue;
        }
        let id = goal.clone();
        let Ok(Some(record)) = daemon.store.call(move |store| store.team_goal(&id)).await else {
            continue;
        };
        if record.is_archived {
            continue;
        }
        let Ok(policy) = crate::teams::data::review_policy(&daemon.store, &record.team).await
        else {
            continue;
        };
        if news::wakes(
            &notes,
            |job| risky.contains(job),
            &policy,
            jiff::Timestamp::now(),
        ) {
            tracing::info!(
                goal,
                notes = notes.len(),
                "news of a goal's tasks wakes its conversation"
            );
            leads.ensure_slot(daemon, &record, None);
        }
    }
}
