//! `delegate`: checks a main account's request (`docs/delegation.md`「執行流程」1) and
//! starts the task. The caller is the account whose hub carried the connection; its folder
//! is the Linux working folder that connection reported.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_model::{Instance, InstanceId, InstanceRef};
use cm_proto::{TeamEligibility, TeamJob, TeamJobState, TeamSpeaker};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::Team;
use super::agents::{self, Agent, run::kept_task};
use super::board::{self, Entry};
use super::folders::{check_leader_writes, place, resolve_cwd, shown};
use super::git::Git;
use super::limits;
use super::models;
use super::naming;
use super::note::Note;
use super::notify::parent::ConversationSeen;
use super::orders;
use super::orders::queue::MAX_OPEN_TASKS;
use super::roles::lead::LeadCaller;
use super::roles::place::QueueKey;
use crate::mcp::HubCaller;

/// How long after handing out a task whose conversation is unknown its transcripts are read.
const BACKFILL_AFTER: std::time::Duration = std::time::Duration::from_secs(10);

/// Who calls the team tools, and from where.
#[derive(Debug, Clone)]
pub(crate) struct Caller {
    pub(crate) leader: InstanceId,
    /// The Linux working folder of the session, on this computer.
    pub(crate) cwd: PathBuf,
    /// The Claude Code process on the other end, as its Linux said; `None` from an older
    /// hub. Which conversation it is in is read when needed (`notify::parent`).
    pub(crate) process: Option<HubCaller>,
    /// It connected through Claude Manager's plugin for Claude Desktop's Code tab
    /// ([`super::DESKTOP_SERVER_ID`]): Claude Manager cannot type into its conversation.
    pub(crate) is_desktop: bool,
    pub(super) seen: ConversationSeen,
    /// The tasks it works on: an account's own old queue, or its team's role tasks.
    pub(super) queue: QueueKey,
    /// A team's 監工: the goal whose main conversation calls, and that conversation.
    pub(super) lead: Option<LeadCaller>,
}

impl Caller {
    pub(crate) fn new(leader: InstanceId, cwd: PathBuf, process: Option<HubCaller>) -> Self {
        Self {
            leader,
            cwd,
            process,
            is_desktop: false,
            seen: ConversationSeen::default(),
            queue: QueueKey::Leader(leader),
            lead: None,
        }
    }

    /// 監工 `lead` of a team, run by `account` now. Its folder is the team's to say, and its
    /// conversation is the goal's session, so neither is asked of its Linux.
    pub(in crate::team) fn of_lead(account: InstanceId, lead: LeadCaller) -> Self {
        Self {
            leader: account,
            cwd: PathBuf::new(),
            process: None,
            is_desktop: false,
            seen: ConversationSeen::default(),
            queue: QueueKey::Team(lead.team.clone()),
            lead: Some(lead),
        }
    }

    /// The same caller, in Claude Desktop's Code tab when `is_desktop`.
    pub(crate) fn in_desktop(mut self, is_desktop: bool) -> Self {
        self.is_desktop = is_desktop;
        self
    }

    /// The team whose role tasks a 監工 works on; `None` for an account's own tools.
    pub(in crate::team) fn team(&self) -> Option<&str> {
        match &self.queue {
            QueueKey::Team(team) => Some(team),
            QueueKey::Leader(_) => None,
        }
    }

    /// Whether it may read and steer the tasks of its queue: an account while its old tools
    /// are open to it (`Team::admits_leader`), a 監工 while its team is there.
    pub(in crate::team) async fn admitted(&self, team: &Team) -> Result<(), String> {
        match &self.queue {
            QueueKey::Leader(leader) => team.admits_leader(*leader).await,
            QueueKey::Team(id) => team
                .role_team(id)
                .await
                .map(drop)
                .ok_or_else(|| "this team was deleted, so its tasks are gone".to_owned()),
        }
    }

    /// Whether it may make a worker work again (resume, reply, answer, send back, retry,
    /// message): an account that is not itself working for another (`Team::admits`). A
    /// 監工's connection carries its run's own token, so a member's run in the same Linux
    /// cannot speak for it.
    pub(in crate::team) async fn admitted_to_hand(&self, team: &Team) -> Result<(), String> {
        match &self.queue {
            QueueKey::Leader(leader) => team.admits(*leader).await,
            QueueKey::Team(_) => self.admitted(team).await,
        }
    }
}

pub(super) struct Delegation {
    /// The helper: an account or an agent on this computer, never both.
    pub(super) account: Option<String>,
    pub(super) agent: Option<String>,
    pub(super) task: String,
    pub(super) title: String,
    /// How the main account will judge it done; checked already.
    pub(super) criteria: Option<String>,
    pub(super) priority: cm_proto::TeamPriority,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) base: Option<String>,
}

impl Team {
    pub(super) async fn delegate(
        self: &Arc<Self>,
        caller: &Caller,
        request: Delegation,
    ) -> Result<Value, String> {
        if self.is_closing() {
            return Err("Claude Manager is stopping".into());
        }
        limits::message(&request.task, "task")?;
        let title = limits::title(&request.title)?;
        let model = request.model.as_deref().map(limits::model).transpose()?;
        let effort = request
            .effort
            .as_deref()
            .map(limits::effort_word)
            .transpose()?;
        let base = request
            .base
            .as_deref()
            .map(limits::base)
            .transpose()?
            .unwrap_or_else(|| "HEAD".to_owned());
        let leader = caller.leader;
        let caps = self.caps(leader).await;
        if !self
            .rate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .admit(leader, Instant::now(), caps.per_minute)
        {
            return Err(format!(
                "this account handed over {} tasks in the last minute; try again shortly",
                caps.per_minute
            ));
        }
        self.admits(leader).await?;
        let chosen = match (request.account.as_deref(), request.agent.as_deref()) {
            (Some(account), None) => Chosen::Account(Box::new(self.helper(leader, account).await?)),
            (None, Some(agent)) => Chosen::Agent(self.permitted_agent(leader, agent).await?),
            (Some(_), Some(_)) => return Err("name an account or an agent, not both".into()),
            (None, None) => {
                return Err(
                    "name the account or the agent to hand the task to; the helpers tool lists them"
                        .into(),
                );
            }
        };
        let helper_name = chosen.name().to_owned();
        let folders = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
        let (cwd, account) = (caller.cwd.clone(), chosen.account());
        let (repository, folder) = tokio::task::spawn_blocking(move || {
            let resolved = resolve_cwd(&cwd, &folders, leader)?;
            let place = place(&resolved, &folders, leader)?;
            if account.is_none() {
                check_leader_writes(place.folder, leader)?;
            }
            Ok::<_, String>((place.repository, place.folder.clone()))
        })
        .await
        .map_err(|_| "the working folder could not be checked".to_owned())??;
        if let Some(helper) = account {
            self.check_shareable(&folder, helper, &helper_name).await?;
        }
        // Resolved now, in the main account's own Linux, which runs and sees the same
        // repository: later commits on its branch do not move the task's start.
        let git = Git {
            linux: self.linux.as_ref(),
            account: leader,
            origin: "team:delegate".to_owned(),
        };
        let base = git.commit(&repository, &base).await?;
        let slug = chosen.slug();
        let (model, effort) = self.choice(&chosen, model, effort).await?;
        // Ids stay unique against the database too, in case it could not all be read.
        let stored: HashSet<String> = self
            .store
            .call(|store| store.list_team_jobs())
            .await
            .map_err(|_| "Claude Manager could not read its tasks".to_owned())?
            .into_iter()
            .map(|job| job.id)
            .collect();
        let number = self.take_numbers(leader, 1).await?;
        // Asked of the caller's Linux before the task exists: a task is born with its parent.
        let conversation = self.caller_conversation(caller, true).await;
        let created = {
            let mut board = self.board();
            let open = board.count_open(&super::roles::place::QueueKey::Leader(leader));
            if open >= MAX_OPEN_TASKS {
                return Err(format!(
                    "this account keeps {open} unfinished tasks, and at most {MAX_OPEN_TASKS}; \
                     accept or cancel some first"
                ));
            }
            let id = naming::job_id(|id| board.contains(id) || stored.contains(id))
                .ok_or("Claude Manager could not pick a task id")?;
            let worktree = naming::worktree(&repository, &slug, &id);
            let now = Timestamp::now();
            let entry = Entry {
                note: Some(Note::Starting {
                    base: short(&base).to_owned(),
                }),
                job: TeamJob {
                    risk: cm_proto::TeamRisk::Normal,
                    id: id.clone(),
                    leader,
                    number,
                    priority: request.priority,
                    rank: orders::new_rank(now, 0),
                    eligibility: chosen.eligibility(),
                    depends_on: Vec::new(),
                    waiting: None,
                    folder: repository.display().to_string(),
                    base: None,
                    round: 0,
                    reviewing: false,
                    cancelling: false,
                    question: None,
                    helper: chosen.account(),
                    agent: chosen.agent_id(),
                    helper_name: helper_name.clone(),
                    title,
                    // It starts in the scheduler's pass below when there is room.
                    state: TeamJobState::Queued,
                    branch: naming::branch(&slug, &id),
                    worktree: worktree.display().to_string(),
                    model: model.clone(),
                    effort: effort.clone(),
                    step: None,
                    summary: None,
                    note: None,
                    note_kind: None,
                    worktree_queue: None,
                    changed_files: None,
                    session: None,
                    cleaned: false,
                    conversation: conversation.as_ref().map(|found| found.session.clone()),
                    from_desktop: conversation.as_ref().is_some_and(|found| found.is_desktop),
                    run_started_at: None,
                    run_ended_at: None,
                    created_at: now,
                    updated_at: now,
                    place: None,
                },
                base: String::new(),
                session: None,
                worked: std::time::Duration::ZERO,
                running_since: None,
                outcome: None,
                pending: None,
                task: match &chosen {
                    Chosen::Agent(agent) => kept_task(agent.kind, &request.task),
                    Chosen::Account(_) => None,
                },
                wish: None,
                step_sent_at: None,
                is_step_unsent: false,
                order: orders::Order {
                    origin_cwd: Some(caller.cwd.display().to_string()),
                    base_ref: Some(base.clone()),
                    spec: Some(request.task.clone()),
                    criteria: request.criteria.clone(),
                    model,
                    effort,
                },
                yielding_to: None,
                run_cause: (cm_proto::TeamAttemptCause::Task, None),
                is_handed_now: true,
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
            };
            let job = self.view(&entry);
            board.insert(entry);
            job
        };
        self.publish(created.clone());
        self.save(&created.id).await;
        self.record_created(&created, TeamSpeaker::Leader).await;
        // Started at once when its worker has room and the factory runs; otherwise it waits.
        self.schedule().await;
        if let Some(entry) = self.board().get_mut(&created.id) {
            entry.is_handed_now = false;
        }
        let created = self.job(&created.id).unwrap_or(created);
        tracing::info!(job = %created.id, %leader, kind = chosen.kind(), "handed over a task");
        match &conversation {
            Some(found) => tracing::info!(
                job = %created.id,
                conversation = %found.session,
                source = found.source.name(),
                is_desktop = found.is_desktop,
                "a task's conversation is known"
            ),
            None => {
                tracing::info!(
                    job = %created.id,
                    has_process = caller.process.is_some(),
                    "a task's conversation is not known yet"
                );
                // Its transcript holds the call once the answer is written.
                let team = Arc::clone(self);
                tokio::spawn(async move {
                    tokio::time::sleep(BACKFILL_AFTER).await;
                    team.backfill(leader).await;
                });
            }
        }
        // An agent works on this computer: its worktree is this computer's path. Linux sees
        // the same folder at the path shown.
        let worktree = shown(Path::new(&created.worktree));
        let mut answer = json!({
            "job": created.id,
            "number": orders::label(created.number),
            "helper": helper_name,
            "type": chosen.kind(),
            "branch": created.branch,
            "worktree": worktree,
            "base": base,
            "state": board::state_name(created.state),
            "note": format!(
                "{helper_name} starts from {short} (your HEAD unless you named a base); changes \
                 you have not committed are not included. It works in {worktree} on {branch}; \
                 after reviewing it, you can `git merge {branch}`. This conversation is told when \
                 it finishes, fails or pauses, or its helper writes to you; use wait only when \
                 you must block until then.",
                short = short(&base),
                branch = created.branch,
            ),
        });
        if let Some(waiting) = &created.waiting {
            answer["waiting"] = json!(waiting.reason);
        }
        Ok(answer)
    }

    /// The model and effort a task runs with: what the main account picked, checked against
    /// what the helper offers, or else an agent's own defaults. An account whose list was
    /// never read takes any model name (its Claude Code checks it) and Claude Code's efforts.
    async fn choice(
        &self,
        chosen: &Chosen,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<(Option<String>, Option<String>), String> {
        match chosen {
            Chosen::Account(instance) => {
                match self.account_models(instance.id).await {
                    Some((models, _)) => {
                        models::check(&models, model.as_deref(), effort.as_deref())?;
                    }
                    None => {
                        effort.as_deref().map(limits::effort).transpose()?;
                    }
                }
                Ok((model, effort))
            }
            Chosen::Agent(agent) if model.is_none() && effort.is_none() => {
                Ok((self.default_model(agent), agent.effort.clone()))
            }
            Chosen::Agent(agent) => {
                let models = self
                    .models_of(agent.kind, &agent.program, false)
                    .await
                    .map_err(|problem| {
                        format!(
                            "Claude Manager could not read the models {} offers ({}); leave out \
                             model and effort to use its own",
                            agent.name,
                            agents::options::english(&problem)
                        )
                    })?;
                models::check(&models, model.as_deref(), effort.as_deref())?;
                let effort = match (&model, effort) {
                    (_, Some(effort)) => Some(effort),
                    // The agent's own effort, if the task's model takes it.
                    (Some(model), None) => {
                        models::effort_for(&models, Some(model), agent.effort.clone())
                    }
                    (None, None) => agent.effort.clone(),
                };
                Ok((model.or_else(|| self.default_model(agent)), effort))
            }
        }
    }

    /// One of the accounts `leader` may hand tasks to, by name, `claudeN`, slot or id.
    pub(super) async fn helper(
        &self,
        leader: InstanceId,
        reference: &str,
    ) -> Result<Instance, String> {
        if reference.len() > 200 {
            return Err("account is too long".into());
        }
        let parsed = InstanceRef::parse(reference);
        let found = self
            .store
            .call(move |store| match parsed {
                InstanceRef::Id(id) => store.instance(id),
                InstanceRef::Slot(slot) => store.instance_by_slot(slot),
                InstanceRef::Name(name) => store.instance_by_name(&name),
            })
            .await
            .map_err(|_| "Claude Manager could not read its accounts".to_owned())?;
        let settings = self.settings(leader).await?;
        match found {
            Some(helper) if settings.helpers.contains(&helper.id) => Ok(helper),
            _ => Err(format!(
                "{} is not one of the accounts this account may hand tasks to; the helpers tool lists them",
                super::stream::clean(reference, 60)
            )),
        }
    }
}

/// Who a new task goes to.
enum Chosen {
    Account(Box<Instance>),
    Agent(Agent),
}

impl Chosen {
    fn name(&self) -> &str {
        match self {
            Self::Account(instance) => instance.name.as_str(),
            Self::Agent(agent) => &agent.name,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Account(_) => "account",
            Self::Agent(_) => "agent",
        }
    }

    fn account(&self) -> Option<InstanceId> {
        match self {
            Self::Account(instance) => Some(instance.id),
            Self::Agent(_) => None,
        }
    }

    fn agent_id(&self) -> Option<String> {
        match self {
            Self::Account(_) => None,
            Self::Agent(agent) => Some(agent.id.clone()),
        }
    }

    /// For branch names; `claudeN` or the agent's id when nothing of the name fits.
    fn slug(&self) -> String {
        match self {
            Self::Account(instance) => {
                naming::slug(instance.name.as_str(), &instance.slot.command())
            }
            Self::Agent(agent) => naming::slug(&agent.name, &agent.id),
        }
    }

    /// Pinned to this worker.
    fn eligibility(&self) -> TeamEligibility {
        match self {
            Self::Account(instance) => TeamEligibility {
                accounts: vec![instance.id],
                ..TeamEligibility::default()
            },
            Self::Agent(agent) => TeamEligibility {
                agents: vec![agent.id.clone()],
                ..TeamEligibility::default()
            },
        }
    }
}

/// A commit id as people read it.
fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}
