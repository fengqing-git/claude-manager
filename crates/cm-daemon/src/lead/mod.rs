//! The 監工 main conversations of role-based teams (`docs/role-teams.md`, part C): each goal
//! runs on a member of its team's 監工 role through the daemon's chat engine, moves to the
//! next member when that one cannot go on, and stays out of the accounts' own conversation
//! lists.
//!
//! A goal's record is the store's; a goal that runs, or waits for a lead, has a [`run`] task
//! of its own (a slot here), which ends when the goal goes idle. News of its tasks wakes an
//! idle goal as the team's review policy says; the person opening it (`teams.openGoal`)
//! always does.

mod first;
mod follow;
mod goals;
mod grants;
pub(crate) mod handlers;
mod limits;
mod live;
mod menu;
mod news;
mod owned;
mod pending;
mod pick;
mod prompt;
mod run;
mod share;
mod start;
#[cfg(all(feature = "fake", unix))]
pub(crate) mod testing;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ApiError, Event, LEAD_ROLE, TeamGoal, TeamMemberRef};
use cm_store::TeamGoalRecord;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

pub(crate) use follow::{follow, prepare};
use goals::Shown;
use pick::Member;
use run::Command;

use crate::daemon::Daemon;
use crate::teams::{AssignmentKey, RunningSource};

/// How long a goal's conversation may go without a turn while nobody watches it before its
/// program ends (`idle`). A guess the owner may change (`docs/role-teams.md`〈閒置〉).
const IDLE: Duration = Duration::from_secs(30 * 60);
/// How long a lead's Claude Code may take to get going once its terminal opened (an install
/// of Claude Code comes before that): past it the goal waits, saying so. A guess.
pub(crate) const READY: Duration = Duration::from_secs(90);
/// How often runs and idle goals' news are looked over.
const TICK: Duration = Duration::from_secs(30);
/// How long a menu of Claude Code's own may hold a lead's terminal before the goal says so
/// (`menuSince`): long enough for someone using it in the terminal, short enough for a person
/// who waits on an answer. A guess the owner may change (`docs/role-teams.md`).
pub(crate) const MENU: Duration = Duration::from_secs(90);
/// How long `teams.startGoal` and `teams.openGoal` wait for a lead to be chosen.
const SETTLE_WAIT: Duration = Duration::from_secs(20);
const END_WAIT: Duration = Duration::from_secs(30);
/// How long the daemon's stop waits for every goal's conversation to end.
const STOP_WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) idle: Duration,
    pub(crate) tick: Duration,
    /// How long a lead's Claude Code may take to get going once its terminal opened.
    pub(crate) ready: Duration,
    /// How long a menu may hold a lead's terminal before the goal says so.
    pub(crate) menu: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            idle: IDLE,
            tick: TICK,
            ready: READY,
            menu: MENU,
        }
    }
}

/// One goal that runs or waits for a lead.
pub(crate) struct Slot {
    pub(crate) goal: String,
    pub(crate) team: String,
    shown: Mutex<Shown>,
    /// The member whose Claude Code runs it, while one does.
    running: Mutex<Option<Member>>,
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    /// Cancelled once its task ended.
    done: CancellationToken,
}

impl Slot {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        lock(&self.shown)
    }

    fn running(&self) -> Option<Member> {
        lock(&self.running).clone()
    }

    fn set_running(&self, member: Option<Member>) {
        *lock(&self.running) = member;
    }

    fn send(&self, command: Command) -> bool {
        self.commands.send(command).is_ok()
    }
}

/// The goals' main conversations the daemon runs (`Daemon::leads`).
#[derive(Default)]
pub(crate) struct Leads {
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// Held while a goal's record is read, changed and kept.
    writing: tokio::sync::Mutex<()>,
    grants: grants::Grants,
    book: limits::Book,
    guard: news::Guard,
    owned: owned::Owned,
    timing: RwLock<Timing>,
    /// News a test hands the goals instead of the tasks' notifications.
    #[cfg(all(feature = "fake", unix))]
    test_news: Mutex<Option<Arc<testing::TestNews>>>,
}

impl std::fmt::Debug for Leads {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Leads").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values; whole after any panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Leads {
    pub(crate) fn timing(&self) -> Timing {
        *self.timing.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Arc<Slot>>> {
        lock(&self.slots)
    }

    fn slot(&self, goal: &str) -> Option<Arc<Slot>> {
        self.slots().get(goal).cloned()
    }

    /// How many of `team`'s main conversations run now.
    pub(crate) fn running_goals(&self, team: &str) -> usize {
        self.slots()
            .values()
            .filter(|slot| slot.team == team && slot.running().is_some())
            .count()
    }

    /// Makes `member` the one that runs `slot`'s goal, unless it runs `concurrency` of the
    /// team's other goals already: counted and taken at once, so two goals starting together
    /// cannot both take its last place.
    fn claim(&self, slot: &Slot, member: &Member, concurrency: u32) -> bool {
        let slots = self.slots();
        let runs = slots
            .values()
            .filter(|other| {
                other.team == slot.team
                    && other.goal != slot.goal
                    && other
                        .running()
                        .is_some_and(|running| running.id == member.id)
            })
            .count();
        if runs >= concurrency as usize {
            return false;
        }
        slot.set_running(Some(member.clone()));
        true
    }

    /// Ends every goal's conversation as the daemon stops, before the accounts do: their
    /// programs ending with the accounts is no reason to move a goal to another lead.
    pub(crate) async fn stop_all(&self) {
        let slots: Vec<Arc<Slot>> = self.slots().values().cloned().collect();
        if slots.is_empty() {
            return;
        }
        let ends = slots.iter().map(|slot| async move {
            let (reply, ended) = tokio::sync::oneshot::channel();
            if slot.send(Command::End(reply)) {
                let _ = ended.await;
            }
            slot.done.cancelled().await;
        });
        if tokio::time::timeout(STOP_WAIT, futures::future::join_all(ends))
            .await
            .is_err()
        {
            tracing::warn!("some goals' main conversations did not end in time");
        }
        tracing::info!(goals = slots.len(), "ended the goals' main conversations");
    }

    /// Ends `team`'s main conversations, as its deletion begins. Their conversations stay
    /// with the account that ran them last and are no longer hidden once the team is gone.
    pub(crate) async fn end_team(&self, team: &str) {
        let slots: Vec<Arc<Slot>> = self
            .slots()
            .values()
            .filter(|slot| slot.team == team)
            .cloned()
            .collect();
        for slot in &slots {
            let (reply, ended) = tokio::sync::oneshot::channel();
            if slot.send(Command::End(reply)) {
                let _ = tokio::time::timeout(END_WAIT, ended).await;
            }
            let _ = tokio::time::timeout(END_WAIT, slot.done.cancelled()).await;
            self.grants.revoke_goal(&slot.goal);
        }
        tracing::info!(
            team,
            goals = slots.len(),
            "ended a team's main conversations"
        );
    }

    /// Whether `session` is a team goal's main conversation.
    pub(crate) fn is_goal_session(&self, session: &str) -> bool {
        self.owned.is_goal_session(session)
    }

    /// Reads goal `goal`, lets `edit` change it, keeps it and tells everyone. `edit` refuses
    /// by answering an error; nothing is kept then.
    async fn change(
        &self,
        daemon: &Daemon,
        goal: &str,
        edit: impl FnOnce(&mut TeamGoalRecord) -> Result<(), ApiError> + Send,
    ) -> Result<TeamGoalRecord, ApiError> {
        let saved = {
            let _writing = self.writing.lock().await;
            let id = goal.to_owned();
            let mut record = daemon
                .store
                .call(move |store| store.team_goal(&id))
                .await?
                .ok_or_else(|| goal_not_found(goal))?;
            edit(&mut record)?;
            record.updated_at = Timestamp::now();
            let kept = record.clone();
            daemon
                .store
                .call(move |store| store.save_team_goal(&kept))
                .await?;
            record
        };
        if let Some(session) = &saved.session {
            self.owned.goal_session(daemon, &saved.id, session).await;
        }
        self.publish(daemon, &saved).await;
        Ok(saved)
    }

    /// The goal as clients see it now.
    async fn view(&self, daemon: &Daemon, record: &TeamGoalRecord) -> TeamGoal {
        let shown = self
            .slot(&record.id)
            .map(|slot| slot.shown().clone())
            .unwrap_or_default();
        let name = match record.lead {
            Some(id) => lead_name(daemon, &record.team, id).await,
            None => None,
        };
        goals::view(record, &shown, name)
    }

    async fn publish(&self, daemon: &Daemon, record: &TeamGoalRecord) {
        let view = self.view(daemon, record).await;
        daemon.events.publish(Event::TeamsGoal(Box::new(view)));
    }

    /// The goal's slot, made and its task started when it has none; `settled` hears once its
    /// task decided who runs it, or that nobody can.
    fn ensure_slot(
        self: &Arc<Self>,
        daemon: &Arc<Daemon>,
        record: &TeamGoalRecord,
        settled: Option<tokio::sync::oneshot::Sender<()>>,
    ) -> Arc<Slot> {
        let mut slots = self.slots();
        if let Some(slot) = slots.get(&record.id) {
            slot.send(Command::Open(settled));
            return Arc::clone(slot);
        }
        let slot = run::spawn(daemon, record, settled);
        slots.insert(record.id.clone(), Arc::clone(&slot));
        slot
    }

    /// The task of `slot` ends, unless someone opened its goal, or news came, while it was
    /// going idle (`may_wake`): then it goes on, and true. Asked while no command can come in
    /// between, so none is lost.
    fn release(
        &self,
        slot: &Arc<Slot>,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>,
        settled: &mut Vec<tokio::sync::oneshot::Sender<()>>,
        may_wake: bool,
    ) -> bool {
        let mut slots = self.slots();
        let mut wakes = false;
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Open(reply) => {
                    settled.extend(reply);
                    wakes = may_wake;
                }
                Command::News => wakes = may_wake,
                Command::End(reply) => {
                    let _ = reply.send(());
                    wakes = false;
                    break;
                }
                Command::Archive | Command::Recheck => {}
            }
        }
        if wakes {
            return true;
        }
        if slots
            .get(&slot.goal)
            .is_some_and(|kept| Arc::ptr_eq(kept, slot))
        {
            slots.remove(&slot.goal);
        }
        false
    }

    /// Tells the teams how many main conversations each 監工 assignment runs.
    fn tell_running(&self, daemon: &Daemon) {
        let mut counts: HashMap<AssignmentKey, u32> = HashMap::new();
        for slot in self.slots().values() {
            if let Some(member) = slot.running() {
                let key = (
                    slot.team.clone(),
                    LEAD_ROLE.to_owned(),
                    TeamMemberRef::Account(member.id),
                );
                *counts.entry(key).or_default() += 1;
            }
        }
        daemon.teams.set_running(RunningSource::Goals, counts);
        daemon.team.leads_changed();
    }

    fn first_folder(daemon: &Daemon) -> PathBuf {
        daemon.paths.data_dir().join("leads")
    }
}

impl crate::team::LeadGate for Leads {
    fn admits_lead_server(
        &self,
        instance: InstanceId,
        server: &str,
        session: Option<&str>,
    ) -> Result<crate::team::LeadAdmission, String> {
        self.grants.admits(instance, server, session)
    }

    fn lead_caller(&self, instance: InstanceId, grant: u64) -> Option<crate::team::LeadCaller> {
        self.grants.caller(instance, grant)
    }

    fn is_goal_session(&self, session: &str) -> bool {
        Leads::is_goal_session(self, session)
    }

    fn led_goals(&self, account: InstanceId) -> Vec<(String, String)> {
        let mut led: Vec<(String, String)> = self
            .slots()
            .values()
            .filter(|slot| slot.running().is_some_and(|running| running.id == account))
            .map(|slot| (slot.team.clone(), slot.goal.clone()))
            .collect();
        led.sort();
        led
    }
}

/// The server's word, when it turned the daemon's chat engine off for now: leads start
/// nothing then, and the goals that run end after their turn (owner decision of 2026-11-27).
/// The person's own choice of engine for chat tabs does not stop them: a goal has no other
/// engine to run on.
fn engine_paused(daemon: &Daemon) -> Option<String> {
    let server = daemon.chat.surroundings.switch.server();
    server
        .is_chat_engine_off
        .then(|| server.chat_engine_reason.unwrap_or_default())
}

/// The news waiting for the goals: the tasks' notifications, oldest first.
async fn waiting_news(daemon: &Daemon) -> Vec<cm_proto::TeamNotification> {
    #[cfg(all(feature = "fake", unix))]
    if let Some(news) = daemon.leads.test_news() {
        return news.waiting();
    }
    daemon.team.notifications().await
}

/// News that went into a goal's conversation.
async fn news_taken(daemon: &Daemon, ids: Vec<u64>) {
    #[cfg(all(feature = "fake", unix))]
    if let Some(news) = daemon.leads.test_news() {
        news.taken(&ids);
        return;
    }
    daemon.team.notified(ids).await;
}

/// What the team calls lead `id`, else the account's own name.
async fn lead_name(daemon: &Daemon, team: &str, id: InstanceId) -> Option<String> {
    if let Some(name) = daemon
        .teams
        .get(team)
        .and_then(|team| goals::member_name(&team, id))
    {
        return Some(name);
    }
    crate::resolve::instance(daemon, &id.to_string())
        .await
        .ok()
        .map(|instance| instance.name.as_str().to_owned())
}

pub(crate) fn goal_not_found(goal: &str) -> ApiError {
    let shown = if cm_proto::is_goal_id(goal) {
        goal
    } else {
        "?"
    };
    ApiError::not_found("goal", shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(goal: &str, team: &str) -> (Arc<Slot>, tokio::sync::mpsc::UnboundedReceiver<Command>) {
        let (commands, received) = tokio::sync::mpsc::unbounded_channel();
        let slot = Arc::new(Slot {
            goal: goal.into(),
            team: team.into(),
            shown: Mutex::default(),
            running: Mutex::new(None),
            commands,
            done: CancellationToken::new(),
        });
        (slot, received)
    }

    #[test]
    fn a_goal_opened_as_it_goes_idle_goes_on() {
        let leads = Leads::default();
        let (slot, mut received) = slot("oabc12", "gabc12");
        leads.slots().insert(slot.goal.clone(), Arc::clone(&slot));
        let (reply, _answer) = tokio::sync::oneshot::channel();
        slot.send(Command::Open(Some(reply)));
        let mut settled = Vec::new();
        assert!(leads.release(&slot, &mut received, &mut settled, true));
        assert_eq!(settled.len(), 1, "it hears once a lead is chosen");
        assert!(leads.slot("oabc12").is_some(), "it keeps its place");
        assert!(
            !leads.release(&slot, &mut received, &mut settled, true),
            "nothing came since"
        );
        assert!(
            leads.slot("oabc12").is_none(),
            "the next opening makes a new one"
        );
    }

    #[test]
    fn a_goal_that_ends_for_good_is_not_woken() {
        let leads = Leads::default();
        let (slot, mut received) = slot("oabc12", "gabc12");
        leads.slots().insert(slot.goal.clone(), Arc::clone(&slot));
        let (reply, _answer) = tokio::sync::oneshot::channel();
        slot.send(Command::Open(Some(reply)));
        slot.send(Command::News);
        let mut settled = Vec::new();
        assert!(!leads.release(&slot, &mut received, &mut settled, false));
        assert_eq!(settled.len(), 1, "it still hears");
        assert!(leads.slot("oabc12").is_none());
    }

    #[test]
    fn one_members_last_place_goes_to_one_goal() {
        let leads = Leads::default();
        let member = Member {
            id: InstanceId::generate(),
            name: "Work".into(),
        };
        let (first, _a) = slot("oabc12", "gabc12");
        let (second, _b) = slot("oxyz99", "gabc12");
        let (elsewhere, _c) = slot("oqrs77", "gother");
        for slot in [&first, &second, &elsewhere] {
            leads.slots().insert(slot.goal.clone(), Arc::clone(slot));
        }
        assert!(leads.claim(&first, &member, 1));
        assert_eq!(first.running(), Some(member.clone()));
        assert!(!leads.claim(&second, &member, 1), "its one place is taken");
        assert!(leads.claim(&second, &member, 2));
        assert!(
            leads.claim(&elsewhere, &member, 1),
            "another team's assignment counts apart"
        );
        assert!(
            leads.claim(&first, &member, 2),
            "a goal taking it again does not count itself"
        );
    }
}
