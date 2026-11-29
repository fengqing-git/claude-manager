//! Account collaboration: which accounts and agents a main account may hand tasks to, and
//! the tasks.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed, parsed_optional, timestamp};
use crate::error::StoreError;

/// Whether an account may hand tasks to others, and to which, in the user's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSettingsRecord {
    pub instance: InstanceId,
    pub enabled: bool,
    pub helpers: Vec<InstanceId>,
    /// Agents on this computer (`HostAgentRecord::id`).
    pub agents: Vec<String>,
    /// The factory switch; on unless the user turned it off. [`Store::set_team_settings`]
    /// leaves it as it is: [`Store::set_team_factory`] changes it.
    pub factory_running: bool,
}

/// One task as stored; its progress is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamJobRecord {
    pub id: String,
    pub leader: InstanceId,
    /// The account doing it; `None` when an agent does.
    pub helper: Option<InstanceId>,
    pub agent: Option<String>,
    /// The account's or agent's name when the task started.
    pub helper_name: String,
    pub title: String,
    /// `starting`, `working`, `pausing`, `paused`, `done`, `failed` or `cancelled`.
    pub state: String,
    pub branch: String,
    pub worktree: String,
    pub base: String,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub summary: Option<String>,
    pub note: Option<String>,
    pub changed_files: Option<u32>,
    pub timeout_minutes: u32,
    pub worked_seconds: u64,
    pub outcome: Option<String>,
    /// A message the helper has not received yet.
    pub pending_message: Option<String>,
    /// The task itself, kept only for a custom agent: it has no conversation to continue.
    pub task: Option<String>,
    /// The worktree was removed.
    pub cleaned: bool,
    pub run_started_at: Option<Timestamp>,
    pub run_ended_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// The main account's conversation it was handed out in, once known.
    pub parent_conversation: Option<String>,
    /// That conversation is in Claude Desktop (桌面版).
    pub parent_desktop: bool,
    /// Sequential per main account (T-0001).
    pub number: u32,
    /// `urgent`, `high`, `normal` or `low`.
    pub priority: String,
    /// Queue order within a priority, lowest first.
    pub rank: i64,
    /// Who may do it, as JSON; `{}` is anyone.
    pub eligibility: String,
    /// Task ids that must be accepted first, as a JSON array.
    pub depends_on: String,
    /// The repository folder on this computer.
    pub folder: String,
    /// The main account's working folder that handed it out, on this computer.
    pub origin_cwd: Option<String>,
    /// What a task that has not started yet starts from.
    pub base_ref: Option<String>,
    /// The task as handed out, and how it will be judged.
    pub spec: Option<String>,
    pub criteria: Option<String>,
    /// How many times it was sent back.
    pub round: u32,
    /// The worker it left (`account:<uuid>` or `agent:<id>`): someone else takes it while
    /// anyone else can.
    pub avoid_worker: Option<String>,
    /// The team it belongs to (`teams`); `None` only for a task no team took in.
    pub team: Option<String>,
    /// The role it is handed to; `None` for an old task.
    pub role: Option<String>,
    /// The goal whose main conversation handed it out.
    pub goal: Option<String>,
    /// Made before teams (舊紀錄): it finishes under the old rules and is then read-only.
    pub is_legacy: bool,
    /// How many times it changed members.
    pub handovers: u32,
    /// Why it left `avoid_worker`, when Claude Manager moved it (`TeamHandoverCause` in
    /// snake case).
    pub avoid_cause: Option<String>,
    /// The members whose runs kept failing on it since it last reported, as a JSON array of
    /// workers; `None` for none.
    pub failed_members: Option<String>,
    /// The model and effort the task itself asked for when it was handed out; `model` and
    /// `effort` are what its runs used.
    pub asked_model: Option<String>,
    pub asked_effort: Option<String>,
}

/// One entry of a task's history, as JSON (`cm_proto::TeamHistoryEntry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamHistoryRecord {
    pub id: i64,
    pub job: String,
    /// `created`, `attempt`, `review` or `reassigned`.
    pub kind: String,
    pub body: String,
    pub created_at: Timestamp,
}

/// Most history entries kept per task; the oldest go first. Far more than real tasks reach:
/// only a runaway loop gets here.
pub const MAX_TEAM_HISTORY: usize = 1000;

/// States a task cannot leave on its own.
const FINISHED: &str = "('done', 'failed', 'cancelled')";

const JOB_COLUMNS: &str = "id, leader_id, helper_id, agent_id, helper_name, title, state, \
    branch, worktree, base, session_id, model, effort, summary, note, changed_files, \
    timeout_minutes, worked_seconds, outcome, pending_message, task, cleaned, run_started_at, \
    run_ended_at, created_at, updated_at, parent_conversation, number, priority, rank, \
    eligibility, depends_on, folder, origin_cwd, base_ref, spec, criteria, round, avoid_worker, \
    parent_desktop, team_id, role_id, goal_id, is_legacy, handovers, avoid_cause, failed_members, \
    asked_model, asked_effort";

impl Store {
    /// An account's setting; off with no helpers when it was never set.
    pub fn team_settings(&self, instance: InstanceId) -> Result<TeamSettingsRecord, StoreError> {
        let saved: Option<(bool, bool)> = self
            .conn
            .query_row(
                "SELECT enabled, factory_running FROM team_settings WHERE instance_id = ?1",
                [instance.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (enabled, factory_running) = saved.unwrap_or((false, true));
        let mut statement = self.conn.prepare(
            "SELECT helper_id FROM team_helpers WHERE instance_id = ?1 ORDER BY position",
        )?;
        let helpers = statement
            .query_map([instance.to_string()], |row| {
                parsed(row, "helper_id", str::parse::<InstanceId>)
            })?
            .collect::<Result<_, _>>()?;
        let mut statement = self
            .conn
            .prepare("SELECT agent_id FROM team_agents WHERE instance_id = ?1 ORDER BY position")?;
        let agents = statement
            .query_map([instance.to_string()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(TeamSettingsRecord {
            instance,
            enabled,
            helpers,
            agents,
            factory_running,
        })
    }

    /// Replaces an account's setting. Every account and agent named must exist; one listing
    /// itself is refused by the schema.
    pub fn set_team_settings(&mut self, settings: &TeamSettingsRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        for id in std::iter::once(&settings.instance).chain(&settings.helpers) {
            require_account(&tx, *id)?;
        }
        for agent in &settings.agents {
            require_agent(&tx, agent)?;
        }
        let instance = settings.instance.to_string();
        tx.execute(
            "INSERT INTO team_settings (instance_id, enabled) VALUES (?1, ?2) \
             ON CONFLICT(instance_id) DO UPDATE SET enabled = excluded.enabled",
            params![instance, settings.enabled],
        )?;
        tx.execute(
            "DELETE FROM team_helpers WHERE instance_id = ?1",
            [&instance],
        )?;
        for (position, helper) in settings.helpers.iter().enumerate() {
            tx.execute(
                "INSERT INTO team_helpers (instance_id, helper_id, position) VALUES (?1, ?2, ?3)",
                params![instance, helper.to_string(), position as i64],
            )?;
        }
        tx.execute(
            "DELETE FROM team_agents WHERE instance_id = ?1",
            [&instance],
        )?;
        for (position, agent) in settings.agents.iter().enumerate() {
            tx.execute(
                "INSERT INTO team_agents (instance_id, agent_id, position) VALUES (?1, ?2, ?3)",
                params![instance, agent, position as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every task, newest first.
    pub fn list_team_jobs(&self) -> Result<Vec<TeamJobRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {JOB_COLUMNS} FROM team_jobs ORDER BY created_at DESC, id"
        ))?;
        let jobs = statement
            .query_map([], job_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(jobs)
    }

    /// Adds or replaces a task; it names a helper account or an agent, never both. The
    /// accounts it names must exist when they are new to it: a team task outlives the 監工
    /// that handed it out and a finished one the member that did it.
    pub fn save_team_job(&mut self, job: &TeamJobRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let stored: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT leader_id, helper_id FROM team_jobs WHERE id = ?1",
                [&job.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (leader, helper) = stored.unzip();
        if leader.as_deref() != Some(job.leader.to_string().as_str()) {
            require_account(&tx, job.leader)?;
        }
        if let Some(new) = job.helper
            && helper.flatten().as_deref() != Some(new.to_string().as_str())
        {
            require_account(&tx, new)?;
        }
        tx.execute(
            &format!(
                "INSERT OR REPLACE INTO team_jobs ({JOB_COLUMNS}) VALUES \
                 (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
                 ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, \
                 ?33, ?34, ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44, ?45, ?46, ?47, \
                 ?48, ?49)"
            ),
            params![
                job.id,
                job.leader.to_string(),
                job.helper.map(|helper| helper.to_string()),
                job.agent,
                job.helper_name,
                job.title,
                job.state,
                job.branch,
                job.worktree,
                job.base,
                job.session_id,
                job.model,
                job.effort,
                job.summary,
                job.note,
                job.changed_files,
                job.timeout_minutes,
                i64::try_from(job.worked_seconds).unwrap_or(i64::MAX),
                job.outcome,
                job.pending_message,
                job.task,
                job.cleaned,
                job.run_started_at.map(millis),
                job.run_ended_at.map(millis),
                millis(job.created_at),
                millis(job.updated_at),
                job.parent_conversation,
                job.number,
                job.priority,
                job.rank,
                job.eligibility,
                job.depends_on,
                job.folder,
                job.origin_cwd,
                job.base_ref,
                job.spec,
                job.criteria,
                job.round,
                job.avoid_worker,
                job.parent_desktop,
                job.team,
                job.role,
                job.goal,
                job.is_legacy,
                job.handovers,
                job.avoid_cause,
                job.failed_members,
                job.asked_model,
                job.asked_effort,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes one task, and what waits for its conversation; whether it was there.
    pub fn delete_team_job(&mut self, id: &str) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let is_deleted = delete_job_rows(&tx, id)?;
        tx.commit()?;
        Ok(is_deleted)
    }

    /// Deletes `leader`'s finished tasks of its own (old tasks and tasks from before teams)
    /// beyond the `keep` most recently updated, and returns their ids. A team's tasks are the
    /// team's ([`Self::prune_team_tasks`]).
    pub fn prune_team_jobs(
        &mut self,
        leader: InstanceId,
        keep: usize,
    ) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction()?;
        let removed: Vec<String> = {
            let mut statement = tx.prepare(&format!(
                "SELECT id FROM team_jobs WHERE leader_id = ?1 AND state IN {FINISHED} \
                 AND (team_id IS NULL OR is_legacy = 1) \
                 ORDER BY updated_at DESC, id LIMIT -1 OFFSET ?2"
            ))?;
            statement
                .query_map(
                    params![leader.to_string(), i64::try_from(keep).unwrap_or(i64::MAX)],
                    |row| row.get(0),
                )?
                .collect::<Result<_, _>>()?
        };
        for id in &removed {
            delete_job_rows(&tx, id)?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Deletes `team`'s finished tasks handed to its roles beyond the `keep` most recently
    /// updated, and returns their ids. Its old tasks (`is_legacy`) are their main account's.
    /// A task whose merge into its goal's integration branch has not happened stays, and so does
    /// every task of a goal whose branch the person has not landed yet (unless the goal is
    /// archived): their work is what the branch and its final checks are made of.
    pub fn prune_team_tasks(&mut self, team: &str, keep: usize) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.transaction()?;
        let removed: Vec<String> = {
            let mut statement = tx.prepare(&format!(
                "SELECT j.id FROM team_jobs j WHERE j.team_id = ?1 AND j.is_legacy = 0 \
                 AND j.state IN {FINISHED} \
                 AND NOT EXISTS (SELECT 1 FROM team_merge_queue q \
                   WHERE q.job_id = j.id AND q.state != 'merged') \
                 AND NOT EXISTS (SELECT 1 FROM team_integrations i \
                   JOIN team_goals g ON g.id = i.goal_id \
                   WHERE i.goal_id = j.goal_id AND i.repository = j.folder \
                   AND i.state != 'landed' AND g.is_archived = 0) \
                 ORDER BY j.updated_at DESC, j.id LIMIT -1 OFFSET ?2"
            ))?;
            statement
                .query_map(
                    params![team, i64::try_from(keep).unwrap_or(i64::MAX)],
                    |row| row.get(0),
                )?
                .collect::<Result<_, _>>()?
        };
        for id in &removed {
            delete_job_rows(&tx, id)?;
        }
        tx.commit()?;
        Ok(removed)
    }
}

impl Store {
    /// The models the account's Claude Code offered when last asked (JSON), and when.
    pub fn account_models(
        &self,
        instance: InstanceId,
    ) -> Result<Option<(String, Timestamp)>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT models, read_at FROM team_account_models WHERE instance_id = ?1",
                [instance.to_string()],
                |row| Ok((row.get(0)?, timestamp(row, "read_at")?)),
            )
            .optional()?)
    }

    /// Replaces them; the account must exist.
    pub fn set_account_models(
        &mut self,
        instance: InstanceId,
        models: &str,
        read_at: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, instance)?;
        tx.execute(
            "INSERT INTO team_account_models (instance_id, models, read_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(instance_id) DO UPDATE SET models = excluded.models, \
             read_at = excluded.read_at",
            params![instance.to_string(), models, millis(read_at)],
        )?;
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn require_account(tx: &Transaction<'_>, id: InstanceId) -> Result<(), StoreError> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM instances WHERE id = ?1)",
        [id.to_string()],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(StoreError::NotFound {
            what: "account",
            id: id.to_string(),
        })
    }
}

/// Deletes a task with what is kept beside it: its history, waiting notifications, handoff
/// pack, risk mark, dispatch, links and merge item. Whether the task was there.
pub(crate) fn delete_job_rows(tx: &Transaction<'_>, id: &str) -> Result<bool, StoreError> {
    tx.execute("DELETE FROM team_notifications WHERE job_id = ?1", [id])?;
    tx.execute("DELETE FROM team_job_history WHERE job_id = ?1", [id])?;
    tx.execute("DELETE FROM team_handoffs WHERE job_id = ?1", [id])?;
    tx.execute("DELETE FROM team_job_risks WHERE job_id = ?1", [id])?;
    tx.execute("DELETE FROM team_job_dispatch WHERE job_id = ?1", [id])?;
    tx.execute("DELETE FROM team_job_links WHERE job_id = ?1", [id])?;
    tx.execute("DELETE FROM team_merge_queue WHERE job_id = ?1", [id])?;
    // A merge item whose integration task goes waits for another (or `teams.retryMerge`).
    tx.execute(
        "UPDATE team_merge_queue SET integration_job = NULL WHERE integration_job = ?1",
        [id],
    )?;
    Ok(tx.execute("DELETE FROM team_jobs WHERE id = ?1", [id])? > 0)
}

pub(crate) fn require_agent(tx: &Transaction<'_>, id: &str) -> Result<(), StoreError> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM host_agents WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(StoreError::NotFound {
            what: "agent",
            id: id.to_owned(),
        })
    }
}

fn job_from_row(row: &Row<'_>) -> rusqlite::Result<TeamJobRecord> {
    let worked: i64 = row.get("worked_seconds")?;
    Ok(TeamJobRecord {
        id: row.get("id")?,
        leader: parsed(row, "leader_id", str::parse::<InstanceId>)?,
        helper: parsed_optional(row, "helper_id", str::parse::<InstanceId>)?,
        agent: row.get("agent_id")?,
        helper_name: row.get("helper_name")?,
        title: row.get("title")?,
        state: row.get("state")?,
        branch: row.get("branch")?,
        worktree: row.get("worktree")?,
        base: row.get("base")?,
        session_id: row.get("session_id")?,
        model: row.get("model")?,
        effort: row.get("effort")?,
        summary: row.get("summary")?,
        note: row.get("note")?,
        changed_files: row.get("changed_files")?,
        timeout_minutes: row.get("timeout_minutes")?,
        worked_seconds: u64::try_from(worked).unwrap_or(0),
        outcome: row.get("outcome")?,
        pending_message: row.get("pending_message")?,
        task: row.get("task")?,
        cleaned: row.get("cleaned")?,
        run_started_at: optional_timestamp(row, "run_started_at")?,
        run_ended_at: optional_timestamp(row, "run_ended_at")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
        parent_conversation: row.get("parent_conversation")?,
        number: row.get("number")?,
        priority: row.get("priority")?,
        rank: row.get("rank")?,
        eligibility: row.get("eligibility")?,
        depends_on: row.get("depends_on")?,
        folder: row.get("folder")?,
        origin_cwd: row.get("origin_cwd")?,
        base_ref: row.get("base_ref")?,
        spec: row.get("spec")?,
        criteria: row.get("criteria")?,
        round: row.get("round")?,
        avoid_worker: row.get("avoid_worker")?,
        parent_desktop: row.get("parent_desktop")?,
        team: row.get("team_id")?,
        role: row.get("role_id")?,
        goal: row.get("goal_id")?,
        is_legacy: row.get("is_legacy")?,
        handovers: row.get("handovers")?,
        avoid_cause: row.get("avoid_cause")?,
        failed_members: row.get("failed_members")?,
        asked_model: row.get("asked_model")?,
        asked_effort: row.get("asked_effort")?,
    })
}

#[cfg(test)]
#[path = "team_tests.rs"]
pub(crate) mod tests;
