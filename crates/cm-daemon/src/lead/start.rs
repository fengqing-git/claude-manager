//! Taking a goal up on a lead (`docs/role-teams.md`〈怎麼開始〉、〈換人〉): pick the member,
//! decide how its Claude Code comes to the conversation, and start it through the chat engine
//! with the lead's tools and instructions.
//!
//! - A goal that never ran starts a new conversation under an id the daemon made, with the
//!   person's first message.
//! - Otherwise the same session goes on (`--resume`) when the lead stays, or when both the
//!   lead before and this one sync their conversations (one library, `docs/conversation-sync.md`)
//!   and its record is in that library on this computer; a turn the switch cut short goes on
//!   with `[Lead handed over …] Continue where you left off.`
//! - Without that, the new lead starts a new conversation from a brief of the goal's state
//!   (`contextLost`).
//!
//! That line, the brief and the person's messages that waited in the conversation it left
//! wait in `pending` until the new lead's Claude Code took each in.

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::chat::PermissionModeId;
use cm_proto::{
    LEAD_ROLE, Team, TeamActivity, TeamActivityWhat, TeamGoalState, TeamGoalWaitCause,
    TeamGoalWaiting, TeamHandoverCause, TeamLeadChange, TeamMemberRef,
};
use cm_store::TeamGoalRecord;
use jiff::Timestamp;

use super::goals::{self, Shown, named};
use super::pending::{self, Pending};
use super::pick::{Choice, Member, Order};
use super::{Slot, first, limits, prompt};
use crate::chat::runners::{LaunchChoice, LaunchStart, RunnerConfig};
use crate::chat::{Live, TeamStart};
use crate::chat_host::ChatViewerSeat;
use crate::daemon::Daemon;
use crate::team::LeadCaller;

/// Why the goal changes hands, carried until a member takes it.
#[derive(Debug, Clone)]
pub(super) struct Handover {
    pub(super) from: Option<Member>,
    pub(super) cause: Option<TeamHandoverCause>,
    /// A turn was under way: the next lead is told to go on.
    pub(super) is_interrupted: bool,
}

/// What the daemon put into the conversation, waiting to see that it went in.
#[derive(Debug, Clone)]
pub(super) struct Sent {
    /// The key of its `send`, which the conversation's queue names until it went in.
    pub(super) key: String,
    pub(super) what: Sending,
}

#[derive(Debug, Clone)]
pub(super) enum Sending {
    /// The goal's first message, which `first` keeps.
    First,
    /// One of the texts `pending` keeps.
    Pending(String),
    /// News of the goal's tasks, by notification.
    News(Vec<u64>),
}

/// Keys of the daemon's own messages, which a switch does not carry as the person's.
pub(super) const LEAD_KEY: &str = "lead-";
pub(super) const NEWS_KEY: &str = "news-";

pub(super) fn key(prefix: &str) -> String {
    format!("{prefix}{}", uuid::Uuid::new_v4().simple())
}

/// A run under way.
pub(super) struct Started {
    pub(super) live: Arc<Live>,
    pub(super) member: Member,
    pub(super) session: String,
    /// Its hold on the team's lead tools.
    pub(super) grant: u64,
    /// Keeps the host's own idle stop away: the goal's idle rule is the run's.
    pub(super) _seat: ChatViewerSeat,
    /// Counts the run toward its account's limit of work at once (`task_limit`), as Claude's
    /// own sub-sessions count: a lead's conversations and the account's tasks share it.
    pub(super) _counted: crate::team::SubSessionGuard,
    /// What `first` and `pending` kept that went into the conversation's queue.
    pub(super) sent: Vec<Sent>,
}

pub(super) enum TakeUp {
    Started(Box<Started>),
    Waiting(Option<Timestamp>),
    /// The goal, or its team, is gone or archived.
    Over,
}

/// How many members one take-up tries before it waits.
const MAX_TRIES: usize = 8;

/// Why a member could not take the goal up.
enum Failed {
    /// Its folder could not be given to it; said with what to do.
    Folder(String),
    Start(cm_proto::ApiError),
}

/// The goal waits for a lead, as `waiting` says; told only when that changed.
async fn wait_for_lead(
    daemon: &Daemon,
    slot: &Slot,
    record: &TeamGoalRecord,
    waiting: TeamGoalWaiting,
) -> TakeUp {
    let leads = &daemon.leads;
    let until = waiting.until;
    let shown = Shown {
        waiting: Some(waiting),
        ..Shown::default()
    };
    let is_same =
        *slot.shown() == shown && goals::state_of(&record.state) == TeamGoalState::WaitingLead;
    if is_same {
        return TakeUp::Waiting(until);
    }
    if let Some(waiting) = &shown.waiting {
        tracing::info!(
            goal = record.id,
            reason = waiting.reason,
            "a goal waits for a lead"
        );
    }
    *slot.shown() = shown;
    slot.set_running(None);
    leads.tell_running(daemon);
    let _ = leads
        .change(daemon, &record.id, |record| {
            record.state = goals::state_name(TeamGoalState::WaitingLead).to_owned();
            Ok(())
        })
        .await;
    TakeUp::Waiting(until)
}

/// The goal waits after `member`'s Claude Code could not get going (`stuck`), until someone
/// opens it again.
pub(super) async fn not_ready(
    daemon: &Arc<Daemon>,
    slot: &Slot,
    member: &Member,
    stuck: crate::chat::handle::ClaudeStuck,
) {
    let goal = slot.goal.clone();
    let Ok(Some(record)) = daemon.store.call(move |store| store.team_goal(&goal)).await else {
        return;
    };
    let reason = match stuck {
        crate::chat::handle::ClaudeStuck::TrustPrompt => format!(
            "{}'s Claude Code asks whether to trust the goal's folder in a way Claude Manager \
             could not answer; open the goal to try again",
            member.name
        ),
        crate::chat::handle::ClaudeStuck::NotReady => format!(
            "{}'s Claude Code did not get ready within {} seconds of starting; open the goal \
             to try again",
            member.name,
            daemon.leads.timing().ready.as_secs()
        ),
    };
    let waiting = TeamGoalWaiting {
        worker: Some(named(member.id, member.name.clone())),
        until: None,
        reason,
        cause: Some(TeamGoalWaitCause::ClaudeNotReady),
    };
    wait_for_lead(daemon, slot, &record, waiting).await;
}

pub(super) async fn take_up(
    daemon: &Arc<Daemon>,
    slot: &Slot,
    handover: Option<&Handover>,
) -> TakeUp {
    let leads = &daemon.leads;
    let goal = slot.goal.clone();
    let Ok(Some(record)) = daemon.store.call(move |store| store.team_goal(&goal)).await else {
        return TakeUp::Over;
    };
    let Some(team) = daemon.teams.get(&record.team) else {
        return TakeUp::Over;
    };
    if record.is_archived || daemon.shutdown.is_cancelled() {
        return TakeUp::Over;
    }
    if let Some(words) = super::engine_paused(daemon) {
        let waiting = TeamGoalWaiting {
            worker: None,
            until: None,
            reason: format!("the server paused the daemon's chat engine for now: {words}"),
            cause: Some(TeamGoalWaitCause::EnginePaused),
        };
        return wait_for_lead(daemon, slot, &record, waiting).await;
    }
    // The goal stays with the lead that ran it, unless it moves on from one.
    let mut order = match handover.and_then(|handover| handover.from.as_ref()) {
        Some(from) => Order::After(from.id),
        None => record.lead.map_or(Order::First, Order::From),
    };
    // A folder the team no longer has is given to nobody.
    let may_share = team.folders.contains(&record.folder);
    let mut refused_folder: Option<(Member, String)> = None;
    for _ in 0..MAX_TRIES {
        let wanted = super::pick::Wanted {
            team: &team,
            folder: &record.folder,
            may_share,
        };
        match super::pick::choose(daemon, slot, &wanted, order).await {
            Choice::Wait(mut waiting) => {
                if let Some((member, why)) = refused_folder {
                    waiting = TeamGoalWaiting {
                        worker: Some(named(member.id, member.name)),
                        until: waiting.until,
                        reason: format!("the goal's folder could not be shared: {why}"),
                        cause: Some(TeamGoalWaitCause::FolderNotShared),
                    };
                }
                return wait_for_lead(daemon, slot, &record, waiting).await;
            }
            Choice::Take(member) => {
                match launch(daemon, slot, &team, &record, &member, handover).await {
                    Ok(started) => return TakeUp::Started(Box::new(started)),
                    Err(failed) => {
                        slot.set_running(None);
                        match &failed {
                            Failed::Folder(why) => {
                                tracing::warn!(goal = record.id, instance = %member.id, why, "a goal's folder could not be shared with its lead");
                            }
                            Failed::Start(error) => {
                                tracing::warn!(goal = record.id, instance = %member.id, code = %error.code, "a lead could not start a goal's conversation");
                            }
                        }
                        let now = Timestamp::now();
                        leads.book.keep_away(
                            member.id,
                            now.checked_add(limits::UNAVAILABLE_AWAY).unwrap_or(now),
                            TeamHandoverCause::Unavailable,
                        );
                        order = Order::After(member.id);
                        if let Failed::Folder(why) = failed {
                            refused_folder = Some((member, why));
                        }
                    }
                }
            }
        }
    }
    TakeUp::Waiting(None)
}

/// Whether `id`'s conversations are in the one library every account shares.
async fn is_synced(daemon: &Daemon, id: InstanceId) -> bool {
    let is_on = daemon.preferences.borrow().conversation_sync;
    is_on
        && crate::resolve::instance(daemon, &id.to_string())
            .await
            .is_ok_and(|instance| instance.sync_host_sessions)
}

fn new_session() -> String {
    uuid::Uuid::new_v4().hyphenated().to_string()
}

/// How `claude` comes to the goal's conversation on `member`, what goes in first, and
/// whether the conversation before is lost.
struct Plan {
    start: LaunchStart,
    /// The person's first message, from `first`.
    first: Option<String>,
    /// What goes in after it: the line this take-up begins with, then the person's messages.
    pending: Pending,
    is_context_lost: bool,
}

async fn plan(
    daemon: &Daemon,
    record: &TeamGoalRecord,
    member: &Member,
    handover: Option<&Handover>,
) -> Plan {
    let folder = super::Leads::first_folder(daemon);
    let goal = record.id.clone();
    let (first, mut pending) = tokio::task::spawn_blocking(move || {
        (first::read(&folder, &goal), pending::read(&folder, &goal))
    })
    .await
    .unwrap_or_default();
    if let Some(text) = first {
        // Its first message never went in: it starts as new, under the id it was given if
        // it has one, which the bridge finds and takes up should Claude Code have written it.
        return Plan {
            start: LaunchStart::New {
                session: record.session.clone().unwrap_or_else(new_session),
            },
            first: Some(text),
            pending,
            is_context_lost: false,
        };
    }
    let Some(session) = record.session.clone() else {
        return Plan {
            start: LaunchStart::New {
                session: new_session(),
            },
            first: None,
            pending,
            is_context_lost: false,
        };
    };
    let previous = record.lead;
    let is_same = previous == Some(member.id);
    let from_name = handover
        .and_then(|handover| handover.from.as_ref())
        .map(|from| from.name.clone());
    let cause = handover.and_then(|handover| handover.cause);
    let brief = || {
        let jobs: Vec<cm_proto::TeamJob> = crate::team::jobs(daemon)
            .into_iter()
            .filter(|job| {
                job.place
                    .as_ref()
                    .is_some_and(|place| place.goal.as_deref() == Some(record.id.as_str()))
            })
            .collect();
        prompt::brief(&record.title, from_name.as_deref(), cause, &jobs)
    };
    if pending.is_fresh && pending.line.is_some() {
        // The brief a new conversation was to start from never went in, so nothing of it was
        // written: it starts again under the same id, told who has it now.
        if !is_same {
            pending.begin_with(brief(), true);
        }
        return Plan {
            start: LaunchStart::New { session },
            first: None,
            pending,
            is_context_lost: false,
        };
    }
    // Another lead takes the session up only from the one library, and only once its record
    // is there: a `--resume` of a record it cannot read would start an empty conversation.
    let carries = is_same
        || (is_synced(daemon, member.id).await
            && match previous {
                Some(previous) => is_synced(daemon, previous).await,
                None => true,
            }
            && crate::chat::has_record_here(daemon, member.id, &session).await);
    if carries {
        if let Some(handover) = handover.filter(|handover| handover.is_interrupted) {
            let is_back = handover
                .from
                .as_ref()
                .is_some_and(|from| from.id == member.id);
            let line = match from_name.as_deref() {
                Some(_) if is_back => prompt::taken_up_again(&member.name, cause),
                Some(from) => prompt::handed_over(from, &member.name, cause),
                None => prompt::handed_over("the lead before", &member.name, cause),
            };
            pending.begin_with(line, false);
        }
        return Plan {
            start: LaunchStart::Resume { session },
            first: None,
            pending,
            is_context_lost: false,
        };
    }
    tracing::info!(goal = record.id, instance = %member.id, "a goal's conversation can't come along to its new lead; it starts over from a brief");
    pending.begin_with(brief(), true);
    Plan {
        start: LaunchStart::New {
            session: new_session(),
        },
        first: None,
        pending,
        is_context_lost: true,
    }
}

/// The mode the account's own new conversations start in, never full access: nobody chose it
/// for this conversation.
fn mode_for(daemon: &Daemon, member: InstanceId) -> Option<PermissionModeId> {
    let instance = cm_proto::chat::InstanceId::from(member.as_uuid());
    match daemon.chat.known.of(instance).desktop_mode {
        Some(PermissionModeId::Bypass | PermissionModeId::Unknown) | None => None,
        mode => mode,
    }
}

/// What the lead's Claude Code starts on: its own in the 監工 role, else the role's, else
/// Claude Code's own. Read at every start, so the next lead runs on its own, and a change
/// applies from the next time the conversation's program starts.
fn lead_choice(team: &Team, member: InstanceId) -> crate::team::roles::choice::Choice {
    use crate::team::roles::choice::{Choice, for_claude};
    team.roles
        .iter()
        .find(|role| role.id == LEAD_ROLE)
        .map_or_else(Choice::default, |role| {
            for_claude(&[
                &Choice::of_member(role, &TeamMemberRef::Account(member)),
                &Choice::of_role(role),
            ])
        })
}

async fn instructions(daemon: &Daemon, team: &Team) -> String {
    let memory = daemon
        .teams
        .memory(&team.id)
        .await
        .map(|memory| memory.text)
        .unwrap_or_default();
    let account = match team.from_account {
        Some(id) => crate::resolve::instance(daemon, &id.to_string())
            .await
            .ok()
            .map(|instance| instance.name.as_str().to_owned()),
        None => None,
    };
    prompt::instructions(team, &prompt::team_name(team, account.as_deref()), &memory)
}

async fn launch(
    daemon: &Arc<Daemon>,
    slot: &Slot,
    team: &Team,
    record: &TeamGoalRecord,
    member: &Member,
    handover: Option<&Handover>,
) -> Result<Started, Failed> {
    let leads = &daemon.leads;
    let may_share = team.folders.contains(&record.folder);
    super::share::give(daemon, member.id, record, may_share)
        .await
        .map_err(Failed::Folder)?;
    let plan = plan(daemon, record, member, handover).await;
    let session = plan.start.session().to_owned();
    // Hidden before it starts, so that no list ever shows it.
    leads.owned.goal_session(daemon, &record.id, &session).await;
    let granted = leads.grants.grant(
        member.id,
        LeadCaller {
            team: team.id.clone(),
            goal: record.id.clone(),
            session: session.clone(),
        },
    );
    let chosen = lead_choice(team, member.id);
    let mut config = RunnerConfig::new(
        plan.start.clone(),
        LaunchChoice {
            mode: mode_for(daemon, member.id),
            model: chosen.model,
            effort: chosen.effort,
            worktree: None,
        },
    );
    config.title.clone_from(&record.title);
    config.lead = Some(crate::chat::runners::LeadLaunch {
        ready_within: leads.timing().ready,
        server: granted.server,
        instructions: instructions(daemon, team).await,
    });
    let started = daemon
        .chat
        .start_for_team(TeamStart {
            instance: member.id,
            folder: record.folder.clone(),
            team: team.id.clone(),
            goal: record.id.clone(),
            config,
        })
        .await;
    let live = match started {
        Ok(live) => live,
        Err(error) => {
            leads.grants.revoke(granted.id);
            return Err(Failed::Start(error));
        }
    };
    // Kept before anything goes in: the run may end before its Claude Code took it.
    let folder = super::Leads::first_folder(daemon);
    let (goal, kept) = (record.id.clone(), plan.pending.clone());
    let _ = tokio::task::spawn_blocking(move || pending::keep(&folder, &goal, &kept)).await;
    let seat = live.host.chat_viewer();
    let counted = daemon.team.open_sub_session(member.id);
    *slot.shown() = Shown {
        chat: Some(live.chat()),
        host: Some(live.host.id.clone()),
        menu_since: None,
        waiting: None,
    };
    slot.set_running(Some(member.clone()));
    leads.tell_running(daemon);
    let previous = record.lead;
    let is_change = previous.is_some_and(|previous| previous != member.id)
        || (previous.is_none() && handover.is_some_and(|handover| handover.from.is_some()));
    let cause = handover.and_then(|handover| handover.cause);
    let from = previous.map(|previous| {
        let name = handover
            .and_then(|handover| handover.from.as_ref())
            .filter(|from| from.id == previous)
            .map_or_else(
                || goals::member_name(team, previous).unwrap_or_default(),
                |from| from.name.clone(),
            );
        named(previous, name)
    });
    let to = named(member.id, member.name.clone());
    let now = Timestamp::now();
    let kept = leads
        .change(daemon, &record.id, |kept| {
            kept.lead = Some(member.id);
            kept.session = Some(session.clone());
            kept.state = goals::state_name(TeamGoalState::Starting).to_owned();
            if is_change || plan.is_context_lost {
                goals::add_change(
                    kept,
                    TeamLeadChange {
                        from: from.clone(),
                        to: to.clone(),
                        cause,
                        context_lost: plan.is_context_lost,
                        at: now,
                    },
                );
            }
            Ok(())
        })
        .await;
    if let Err(error) = kept {
        tracing::warn!(goal = record.id, code = %error.code, "could not keep who runs a goal");
    }
    if is_change || plan.is_context_lost {
        tracing::info!(goal = record.id, instance = %member.id, ?cause, context_lost = plan.is_context_lost, "a goal's main conversation changed leads");
        let entry = TeamActivity {
            seq: 0,
            at: now,
            role: Some(LEAD_ROLE.to_owned()),
            job: None,
            goal: Some(record.id.clone()),
            worker: Some(to),
            what: TeamActivityWhat::LeadChanged { from, cause },
        };
        if let Err(error) = crate::teams::data::append_activity(
            &daemon.store,
            &daemon.events,
            &team.id,
            vec![entry],
        )
        .await
        {
            tracing::warn!(team = team.id, code = %error.code, "could not add a lead change to the team's activity");
        }
    }
    // What does not go in now waits in `first` and `pending` for the next take-up.
    let mut sent = Vec::new();
    if let Some(text) = plan.first {
        let key = key(LEAD_KEY);
        match daemon.chat.send_as_daemon(&live, key.clone(), text).await {
            Ok(_) => sent.push(Sent {
                key,
                what: Sending::First,
            }),
            Err(error) => {
                tracing::warn!(goal = record.id, code = %error.code, "a goal's conversation did not take its first message");
            }
        }
    }
    for text in plan.pending.texts() {
        let key = key(LEAD_KEY);
        match daemon
            .chat
            .send_as_daemon(&live, key.clone(), text.clone())
            .await
        {
            Ok(_) => sent.push(Sent {
                key,
                what: Sending::Pending(text),
            }),
            Err(error) => {
                tracing::warn!(goal = record.id, code = %error.code, "a goal's conversation did not take a waiting message; it waits for the next take-up");
                break;
            }
        }
    }
    tracing::info!(goal = record.id, instance = %member.id, resumed = plan.start.is_resumed(), "a lead took a goal up");
    Ok(Started {
        sent,
        live,
        member: member.clone(),
        session,
        grant: granted.id,
        _seat: seat,
        _counted: counted,
    })
}
