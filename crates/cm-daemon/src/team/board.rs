//! Every task the daemon knows, in memory: what is stored, plus progress and the handle of
//! the run that owns it. What may happen to a task in each state is decided here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use cm_model::{InstanceId, Language};
use cm_proto::{TeamJob, TeamJobState};
use cm_store::TeamJobRecord;
use tokio::sync::watch;
use tokio::time::Instant;

use super::git::Outcome;
use super::note::Note;
use super::orders::{self, Order};
use super::scheduler::plan::WorkerKey;

/// What `team_jobs.timeout_minutes` (NOT NULL, at least 1) gets. Unused: tasks have had no
/// time limit since 2026-11-19. The most an older version allowed, so that one reading it
/// back after a downgrade stops nothing early.
const UNUSED_TIMEOUT_MINUTES: u32 = 240;

/// What the run that owns a task should do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wish {
    Run,
    Pause,
    Cancel,
    /// The daemon stops: pause, quickly.
    Shutdown,
}

pub(super) struct Entry {
    /// Its `note` and `session` are left empty here: [`Entry::view`] fills them in.
    pub(super) job: TeamJob,
    pub(super) note: Option<Note>,
    /// The commit the branch started from.
    pub(super) base: String,
    pub(super) session: Option<String>,
    /// Time spent working in earlier runs.
    pub(super) worked: Duration,
    pub(super) running_since: Option<Instant>,
    pub(super) outcome: Option<Outcome>,
    /// A message a pause or stop kept from the helper, for the next run.
    pub(super) pending: Option<String>,
    /// The task, kept only for a custom agent: it has no conversation, so it runs again.
    pub(super) task: Option<String>,
    /// Present while a run owns the task.
    pub(super) wish: Option<watch::Sender<Wish>>,
    pub(super) step_sent_at: Option<Instant>,
    pub(super) is_step_unsent: bool,
    /// What a work order keeps beyond its view.
    pub(super) order: Order,
    /// While an urgent task waits for this running one to pause (`scheduler`): its id.
    pub(super) yielding_to: Option<String>,
    /// Why the run under way started, and the review round it answers: for its history.
    pub(super) run_cause: (cm_proto::TeamAttemptCause, Option<u32>),
    /// Handed to its worker just now (`delegate`): it starts even while the worker rests.
    pub(super) is_handed_now: bool,
    /// Runs tried again by itself in a row (`recovery`); back to none once one reports.
    pub(super) retries: u32,
    /// How many of those went on after a run stopped for going quiet (`watchdog`).
    pub(super) check_ins: u32,
    /// Its next run is such a try.
    pub(super) is_retrying: bool,
    /// Who asked for the run under way when it was not Claude Manager itself: the person
    /// trying it again (`team.retry`). For its history.
    pub(super) run_by: Option<cm_proto::TeamSpeaker>,
    /// What the run under way used, as its worker reported it at the end of each turn.
    pub(super) run_tokens: Option<cm_proto::TeamTokens>,
    /// The worker it left (`team.reassign`): someone else takes it while anyone else can.
    pub(super) avoid: Option<WorkerKey>,
    /// Why it left that worker, when Claude Manager moved it (a task of a team): for its
    /// history and the next member's brief. Kept with the task, so a restart keeps it.
    pub(super) avoid_cause: Option<cm_proto::TeamHandoverCause>,
    /// Members of its role whose runs kept failing on it, since it last reported (a task of a
    /// team): it goes to the others, and fails once every member has failed. Kept with the
    /// task, so a restart keeps it.
    pub(super) failed_members: std::collections::BTreeSet<WorkerKey>,
    /// Its run under way pauses to go to another member, for this reason: its member was
    /// paused, taken out of the role or signed out while it ran.
    pub(super) handing_over: Option<cm_proto::TeamHandoverCause>,
    /// Who did its work before the worker on it now, since it was handed over: for the
    /// handover brief if its conversation cannot be resumed.
    pub(super) handed_from: Option<(String, Option<cm_proto::TeamHandoverCause>)>,
    /// The handoff pack a member that went on with the conversation of the one before reads
    /// in its instructions (a team's task).
    pub(super) handed_pack: Option<String>,
    /// `team.clean` is removing its worktree now: nothing runs it meanwhile.
    pub(super) is_cleaning: bool,
    /// The member its `model` and `effort` were last chosen for (a team's task): it goes on
    /// with what they hold; another member starts on its own. Not kept across a restart.
    pub(super) choice_for: Option<WorkerKey>,
}

impl Entry {
    pub(super) fn from_record(record: TeamJobRecord) -> Self {
        let place = crate::teams::convert::place_of(&record);
        let outcome = record
            .outcome
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok());
        let note = record.note.as_deref().and_then(Note::from_stored);
        Self {
            note,
            job: TeamJob {
                risk: cm_proto::TeamRisk::Normal,
                state: parse_state(&record.state),
                id: record.id,
                leader: record.leader,
                number: record.number,
                priority: orders::parse_priority(&record.priority),
                rank: record.rank,
                eligibility: orders::parse_eligibility(&record.eligibility),
                depends_on: orders::parse_dependencies(&record.depends_on),
                waiting: None,
                folder: record.folder,
                base: None,
                round: record.round,
                reviewing: false,
                cancelling: false,
                question: None,
                helper: record.helper,
                agent: record.agent,
                helper_name: record.helper_name,
                title: record.title,
                branch: record.branch,
                worktree: record.worktree,
                model: record.model,
                effort: record.effort,
                step: None,
                summary: record.summary,
                note: None,
                note_kind: None,
                worktree_queue: None,
                changed_files: record.changed_files,
                session: None,
                cleaned: record.cleaned,
                conversation: record.parent_conversation,
                from_desktop: record.parent_desktop,
                run_started_at: record.run_started_at,
                run_ended_at: record.run_ended_at,
                created_at: record.created_at,
                updated_at: record.updated_at,
                place,
            },
            base: record.base,
            session: record.session_id,
            worked: Duration::from_secs(record.worked_seconds),
            running_since: None,
            outcome,
            pending: record.pending_message,
            task: record.task,
            wish: None,
            step_sent_at: None,
            is_step_unsent: false,
            order: Order {
                origin_cwd: record.origin_cwd,
                base_ref: record.base_ref,
                spec: record.spec,
                criteria: record.criteria,
                model: record.asked_model,
                effort: record.asked_effort,
            },
            yielding_to: None,
            run_cause: (cm_proto::TeamAttemptCause::Continue, None),
            is_handed_now: false,
            retries: 0,
            check_ins: 0,
            is_retrying: false,
            run_by: None,
            run_tokens: None,
            avoid: record.avoid_worker.as_deref().and_then(parse_worker),
            avoid_cause: record.avoid_cause.as_deref().and_then(cause_of),
            failed_members: record
                .failed_members
                .as_deref()
                .map(failed_of)
                .unwrap_or_default(),
            handing_over: None,
            handed_from: None,
            handed_pack: None,
            is_cleaning: false,
            choice_for: None,
        }
    }

    /// A task waiting for its first start, without a worker yet.
    pub(super) fn new_waiting(id: String, leader: InstanceId, now: jiff::Timestamp) -> Self {
        Self {
            job: TeamJob {
                risk: cm_proto::TeamRisk::Normal,
                id,
                leader,
                number: 0,
                priority: cm_proto::TeamPriority::Normal,
                rank: 0,
                eligibility: cm_proto::TeamEligibility::default(),
                depends_on: Vec::new(),
                waiting: None,
                folder: String::new(),
                base: None,
                round: 0,
                reviewing: false,
                cancelling: false,
                question: None,
                helper: None,
                agent: None,
                helper_name: String::new(),
                title: String::new(),
                state: TeamJobState::Queued,
                branch: String::new(),
                worktree: String::new(),
                model: None,
                effort: None,
                step: None,
                summary: None,
                note: None,
                note_kind: None,
                worktree_queue: None,
                changed_files: None,
                session: None,
                cleaned: false,
                conversation: None,
                from_desktop: false,
                run_started_at: None,
                run_ended_at: None,
                created_at: now,
                updated_at: now,
                place: None,
            },
            note: None,
            base: String::new(),
            session: None,
            worked: Duration::ZERO,
            running_since: None,
            outcome: None,
            pending: None,
            task: None,
            wish: None,
            step_sent_at: None,
            is_step_unsent: false,
            order: Order::default(),
            yielding_to: None,
            run_cause: (cm_proto::TeamAttemptCause::Task, None),
            is_handed_now: false,
            retries: 0,
            check_ins: 0,
            is_retrying: false,
            run_by: None,
            run_tokens: None,
            avoid: None,
            avoid_cause: None,
            failed_members: std::collections::BTreeSet::new(),
            handing_over: None,
            handed_from: None,
            handed_pack: None,
            is_cleaning: false,
            choice_for: None,
        }
    }

    pub(super) fn record(&self) -> TeamJobRecord {
        let job = &self.job;
        let place = crate::teams::convert::stored_place(job.place.as_ref());
        TeamJobRecord {
            id: job.id.clone(),
            leader: job.leader,
            helper: job.helper,
            agent: job.agent.clone(),
            helper_name: job.helper_name.clone(),
            title: job.title.clone(),
            state: state_name(job.state).to_owned(),
            branch: job.branch.clone(),
            worktree: job.worktree.clone(),
            base: self.base.clone(),
            session_id: self.session.clone(),
            model: job.model.clone(),
            effort: job.effort.clone(),
            summary: job.summary.clone(),
            note: self.note.as_ref().and_then(Note::stored),
            changed_files: job.changed_files,
            timeout_minutes: UNUSED_TIMEOUT_MINUTES,
            worked_seconds: self.elapsed().as_secs(),
            outcome: self
                .outcome
                .as_ref()
                .and_then(|outcome| serde_json::to_string(outcome).ok()),
            pending_message: self.pending.clone(),
            task: self.task.clone(),
            cleaned: job.cleaned,
            run_started_at: job.run_started_at,
            run_ended_at: job.run_ended_at,
            created_at: job.created_at,
            updated_at: job.updated_at,
            parent_conversation: job.conversation.clone(),
            parent_desktop: job.from_desktop,
            number: job.number,
            priority: orders::priority_name(job.priority).to_owned(),
            rank: job.rank,
            eligibility: orders::stored_eligibility(&job.eligibility),
            depends_on: orders::stored_dependencies(&job.depends_on),
            folder: job.folder.clone(),
            origin_cwd: self.order.origin_cwd.clone(),
            base_ref: self.order.base_ref.clone(),
            spec: self.order.spec.clone(),
            criteria: self.order.criteria.clone(),
            round: job.round,
            avoid_worker: self.avoid.as_ref().map(stored_worker),
            team: place.team,
            role: place.role,
            goal: place.goal,
            is_legacy: place.is_legacy,
            handovers: place.handovers,
            avoid_cause: self.avoid_cause.map(cause_name),
            failed_members: (!self.failed_members.is_empty()).then(|| {
                let workers: Vec<String> = self.failed_members.iter().map(stored_worker).collect();
                serde_json::to_string(&workers).unwrap_or_else(|_| "[]".to_owned())
            }),
            asked_model: self.order.model.clone(),
            asked_effort: self.order.effort.clone(),
        }
    }

    /// The task as clients see it, its note in `language`.
    pub(super) fn view(&self, language: Language) -> TeamJob {
        let mut job = self.job.clone();
        job.note = self.note.as_ref().map(|note| note.text(language));
        job.note_kind = self.note.as_ref().map(Note::kind);
        job.worktree_queue = self.note.as_ref().and_then(Note::worktree_queue);
        job.session = self.session.clone();
        job.base = if self.base.is_empty() {
            self.order.base_ref.clone()
        } else {
            Some(self.base.clone())
        };
        job
    }

    /// The repository the worktree belongs to: `<repo>/.claude/worktrees/<name>`.
    pub(super) fn repository(&self) -> Option<PathBuf> {
        PathBuf::from(&self.job.worktree)
            .ancestors()
            .nth(3)
            .map(PathBuf::from)
    }

    /// Whether a later run can go on from this one: with its conversation, or for a custom
    /// agent by running the task again.
    pub(super) fn can_continue(&self) -> bool {
        self.session.is_some() || self.task.is_some()
    }

    /// Who works on the task.
    pub(super) fn worker(&self) -> Worker<'_> {
        match (&self.job.helper, &self.job.agent) {
            (Some(helper), _) => Worker::Account(*helper),
            (None, Some(agent)) => Worker::Agent(agent),
            // Never stored: a task names one or the other.
            (None, None) => Worker::Agent(""),
        }
    }

    /// Time spent working, the current run included.
    pub(super) fn elapsed(&self) -> Duration {
        self.elapsed_until(Instant::now())
    }

    /// What it worked in all, its run under way counted until `until`.
    pub(super) fn elapsed_until(&self, until: Instant) -> Duration {
        self.worked
            + self.running_since.map_or(Duration::ZERO, |since| {
                until.saturating_duration_since(since)
            })
    }
}

/// `account:<uuid>` or `agent:<id>`, as `team_jobs.avoid_worker` keeps a worker.
fn stored_worker(worker: &WorkerKey) -> String {
    match worker {
        WorkerKey::Account(account) => format!("account:{account}"),
        WorkerKey::Agent(agent) => format!("agent:{agent}"),
    }
}

/// A handover cause as `team_jobs.avoid_cause` keeps it: its wire name.
fn cause_name(cause: cm_proto::TeamHandoverCause) -> String {
    serde_json::to_value(cause)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn cause_of(name: &str) -> Option<cm_proto::TeamHandoverCause> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}

/// The members `team_jobs.failed_members` keeps; one that can't be read is left out.
fn failed_of(text: &str) -> std::collections::BTreeSet<WorkerKey> {
    serde_json::from_str::<Vec<String>>(text)
        .unwrap_or_default()
        .iter()
        .filter_map(|worker| parse_worker(worker))
        .collect()
}

fn parse_worker(text: &str) -> Option<WorkerKey> {
    match text.split_once(':')? {
        ("account", id) => id.parse().ok().map(WorkerKey::Account),
        ("agent", id) if !id.is_empty() => Some(WorkerKey::Agent(id.to_owned())),
        _ => None,
    }
}

/// Who works on a task: an account, or an agent on this computer by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Worker<'a> {
    Account(InstanceId),
    Agent(&'a str),
}

#[derive(Default)]
pub(super) struct Board {
    entries: HashMap<String, Entry>,
    /// Roles being deleted (`teams.removeRole`), as `(team, role)`: no task goes to them
    /// meanwhile, so the check that none is unfinished stays true until they are gone.
    closing_roles: std::collections::HashSet<(String, String)>,
    /// What team tasks wait for, kept in memory only (`docs/team-dispatch.md`〈預設決定〉3, 6).
    waits: HashMap<String, Waits>,
    /// Teams whose tasks waiting for the person get another chance at the next pass: a run of
    /// theirs ended, so a member may be free to lend (`dispatch::reroute`).
    reroutes_due: std::collections::HashSet<String>,
    /// When each team's waiting tasks were last given that chance.
    rerouted_at: HashMap<String, Instant>,
    /// What each team's task runs used today (`docs/team-dispatch.md`〈每天的工作時數〉).
    pub(super) budgets: super::budget::Ledger,
}

/// Since when a team task waits for something dispatch gives up on after a while.
#[derive(Debug, Clone, Default)]
pub(super) struct Waits {
    /// It could first start (its dependencies done, its team's factory on): it waits a while
    /// for a member able to do its kind.
    pub(super) ready: Option<Instant>,
    /// Its role (the first) has had nobody who could ever take it: it is routed again.
    pub(super) unplaced: Option<(String, Instant)>,
    /// Lent to its role and not started since: after a while it is routed again.
    pub(super) borrowed: Option<Instant>,
}

impl Board {
    pub(super) fn closing_roles_insert(&mut self, key: (String, String)) {
        self.closing_roles.insert(key);
    }

    pub(super) fn closing_roles_remove(&mut self, key: &(String, String)) {
        self.closing_roles.remove(key);
    }

    /// Whether `role` of `team` is being deleted.
    pub(super) fn is_role_closing(&self, team: &str, role: &str) -> bool {
        self.closing_roles
            .contains(&(team.to_owned(), role.to_owned()))
    }
    pub(super) fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }

    pub(super) fn get_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.get_mut(id)
    }

    pub(super) fn insert(&mut self, entry: Entry) {
        self.entries.insert(entry.job.id.clone(), entry);
    }

    pub(super) fn remove(&mut self, id: &str) -> Option<Entry> {
        self.waits.remove(id);
        // Its runs go with its history.
        self.budgets.forget(id);
        self.entries.remove(id)
    }

    pub(super) fn waits_mut(&mut self, id: &str) -> &mut Waits {
        self.waits.entry(id.to_owned()).or_default()
    }

    /// Forgets since when task `id` could start: it counts again from when it next can.
    pub(super) fn not_ready(&mut self, id: &str) {
        if let Some(waits) = self.waits.get_mut(id) {
            waits.ready = None;
        }
    }

    /// Forgets every wait of task `id`, as when it changes roles.
    pub(super) fn forget_waits(&mut self, id: &str) {
        self.waits.remove(id);
    }

    /// Lets `team`'s tasks waiting for the person be routed again at the next pass.
    pub(super) fn reroute_due(&mut self, team: &str) {
        self.reroutes_due.insert(team.to_owned());
    }

    /// The teams whose tasks waiting for the person are due to be routed again now: at most
    /// once every `every` each; the others stay due.
    pub(super) fn take_reroutes_due(&mut self, now: Instant, every: Duration) -> Vec<String> {
        let due: Vec<String> = self
            .reroutes_due
            .iter()
            .filter(|team| {
                self.rerouted_at
                    .get(*team)
                    .is_none_or(|at| now.saturating_duration_since(*at) >= every)
            })
            .cloned()
            .collect();
        for team in &due {
            self.reroutes_due.remove(team);
            self.rerouted_at.insert(team.clone(), now);
        }
        due
    }

    /// The soonest time after `now` that a wait dispatch keeps runs out.
    pub(super) fn next_wait_end(&self, now: Instant) -> Option<Instant> {
        use super::scheduler::roles::{BORROWED_WAIT, CAPABLE_WAIT, REROUTE_AFTER};
        self.waits
            .values()
            .flat_map(|waits| {
                [
                    waits.ready.map(|since| since + CAPABLE_WAIT),
                    waits
                        .unplaced
                        .as_ref()
                        .map(|(_, since)| *since + REROUTE_AFTER),
                    waits.borrowed.map(|since| since + BORROWED_WAIT),
                ]
            })
            .flatten()
            .filter(|end| *end > now)
            .min()
    }

    /// `gone` left the board. Tasks that depended on it no longer do when it was accepted;
    /// otherwise they keep it, and wait on it as a dependency that will not be accepted.
    /// The tasks whose dependencies changed.
    pub(super) fn forget_dependency(&mut self, gone: &Entry) -> Vec<String> {
        if gone.job.state != TeamJobState::Done {
            return Vec::new();
        }
        let mut changed = Vec::new();
        for entry in self.entries.values_mut() {
            let before = entry.job.depends_on.len();
            entry.job.depends_on.retain(|id| *id != gone.job.id);
            if entry.job.depends_on.len() != before {
                changed.push(entry.job.id.clone());
            }
        }
        changed
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub(super) fn ids(&self, wanted: impl Fn(&TeamJob) -> bool) -> Vec<String> {
        let mut jobs: Vec<&TeamJob> = self
            .entries
            .values()
            .map(|entry| &entry.job)
            .filter(|job| wanted(job))
            .collect();
        jobs.sort_by(|first, second| {
            second
                .created_at
                .cmp(&first.created_at)
                .then_with(|| first.id.cmp(&second.id))
        });
        jobs.into_iter().map(|job| job.id.clone()).collect()
    }

    pub(super) fn jobs_newest_first(&self, language: Language) -> Vec<TeamJob> {
        self.ids(|_| true)
            .iter()
            .filter_map(|id| self.get(id).map(|entry| entry.view(language)))
            .collect()
    }

    fn count(&self, wanted: impl Fn(&TeamJob) -> bool) -> usize {
        self.entries
            .values()
            .filter(|entry| wanted(&entry.job))
            .count()
    }

    /// Whether `account` works on a task for another account right now. Its own team tools
    /// stay closed meanwhile, so tasks are never handed on.
    pub(super) fn is_helping(&self, account: InstanceId) -> bool {
        self.active_helped_by(account) > 0
    }

    pub(super) fn active_helped_by(&self, helper: InstanceId) -> usize {
        self.count(|job| job.helper == Some(helper) && is_active(job.state))
    }

    pub(super) fn active_for_agent(&self, agent: &str) -> usize {
        self.count(|job| job.agent.as_deref() == Some(agent) && is_active(job.state))
    }
}

pub(super) fn is_active(state: TeamJobState) -> bool {
    matches!(
        state,
        TeamJobState::Starting | TeamJobState::Working | TeamJobState::Pausing
    )
}

/// Finished for good: accepted, failed or cancelled. A task waiting for review is not.
pub(super) fn is_finished(state: TeamJobState) -> bool {
    matches!(
        state,
        TeamJobState::Done | TeamJobState::Failed | TeamJobState::Cancelled
    )
}

/// A state `wait` returns for: the task needs the main account's attention. One waiting for
/// a worker does not yet.
pub(super) fn is_settled(state: TeamJobState) -> bool {
    !is_active(state) && !orders::is_waiting(state)
}

pub(super) fn may_pause(state: TeamJobState) -> Result<(), &'static str> {
    match state {
        TeamJobState::Working => Ok(()),
        TeamJobState::Starting => Err("the task is still starting; pause it once it works"),
        TeamJobState::Pausing | TeamJobState::Paused => {
            Err("the task is already pausing or paused")
        }
        TeamJobState::Queued | TeamJobState::ChangesRequested => {
            Err("the task is waiting for a worker; cancel it, or lower its priority")
        }
        TeamJobState::Review => Err("the task waits for your review"),
        TeamJobState::WaitingAnswer => Err("the task waits for an answer to its question"),
        _ => Err("the task has finished"),
    }
}

pub(super) fn may_resume(state: TeamJobState) -> Result<(), &'static str> {
    match state {
        TeamJobState::Paused => Ok(()),
        _ => Err("only a paused task can be resumed"),
    }
}

/// Follow-ups continue the same conversation, so they need one.
pub(super) fn may_reply(state: TeamJobState, has_session: bool) -> Result<(), &'static str> {
    match state {
        TeamJobState::Done | TeamJobState::Review | TeamJobState::Paused | TeamJobState::Failed
            if has_session =>
        {
            Ok(())
        }
        TeamJobState::Done | TeamJobState::Review | TeamJobState::Paused | TeamJobState::Failed => {
            Err("the helper never started a conversation for this task")
        }
        TeamJobState::Queued | TeamJobState::ChangesRequested => {
            Err("the task is waiting for a worker; message_task adds to what it gets")
        }
        TeamJobState::Cancelled => Err("the task was cancelled"),
        TeamJobState::WaitingAnswer => {
            Err("the task waits for an answer to its question; answer it instead")
        }
        _ => Err("the task is still running; wait for it, or pause it first"),
    }
}

pub(super) fn may_cancel(state: TeamJobState) -> Result<(), &'static str> {
    if is_finished(state) {
        Err("the task has finished")
    } else {
        Ok(())
    }
}

pub(super) fn state_name(state: TeamJobState) -> &'static str {
    match state {
        TeamJobState::Queued => "queued",
        TeamJobState::Review => "review",
        TeamJobState::ChangesRequested => "changes_requested",
        TeamJobState::WaitingAnswer => "waiting_answer",
        TeamJobState::Starting => "starting",
        TeamJobState::Working => "working",
        TeamJobState::Pausing => "pausing",
        TeamJobState::Paused => "paused",
        TeamJobState::Done => "done",
        TeamJobState::Failed => "failed",
        TeamJobState::Cancelled => "cancelled",
    }
}

fn parse_state(name: &str) -> TeamJobState {
    [
        TeamJobState::Queued,
        TeamJobState::Starting,
        TeamJobState::Working,
        TeamJobState::Pausing,
        TeamJobState::Paused,
        TeamJobState::Review,
        TeamJobState::ChangesRequested,
        TeamJobState::WaitingAnswer,
        TeamJobState::Done,
        TeamJobState::Cancelled,
    ]
    .into_iter()
    .find(|state| state_name(*state) == name)
    .unwrap_or(TeamJobState::Failed)
}

#[path = "room.rs"]
mod room;
pub(super) use self::room::{Room, is_led_by};

#[cfg(test)]
#[path = "board_tests.rs"]
pub(super) mod tests;
