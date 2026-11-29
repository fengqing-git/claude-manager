//! What a run knows about its task and who does it, read once when the run starts, and the
//! notes that depend on who that is.

use std::path::PathBuf;

use cm_model::InstanceId;
use cm_proto::TeamJobState;

use super::Team;
use super::agents::Agent;
use super::cause;
use super::note::Note;
use super::roles::choice::Choice;
use super::runner::Ended;
use super::scheduler::plan::WorkerKey;
use super::stream;

/// Who does the task.
pub(super) enum Doer {
    Account(InstanceId),
    Agent(Agent),
}

/// What a run needs to know about its task, read once at its start.
pub(super) struct Task {
    pub(super) leader: InstanceId,
    pub(super) leader_name: String,
    /// The account whose Linux runs git for an agent's run: the main account for an old
    /// task, an account of the team for a team's (`roles::git_account`).
    pub(super) git: InstanceId,
    pub(super) git_name: String,
    pub(super) doer: Doer,
    /// The account's or the agent's name.
    pub(super) helper_name: String,
    /// Its name as branch names and commit e-mail addresses have it.
    pub(super) helper_slug: String,
    pub(super) branch: String,
    pub(super) worktree: PathBuf,
    pub(super) repository: PathBuf,
    /// Where a new task's base is read: the main account's working folder when it handed the
    /// task out from inside the repository (its own worktree, say), else the repository.
    pub(super) base_folder: PathBuf,
    pub(super) base: String,
    pub(super) session: Option<String>,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) origin: String,
    /// The task itself, kept for a custom agent.
    pub(super) kept_task: Option<String>,
    /// For a task of a team: its role, duty, the team's memory and a handover.
    pub(super) brief: Option<super::roles::duty::Brief>,
}

impl Task {
    /// A custom agent goes on by running the task again: it needs no conversation.
    pub(super) fn can_rerun(&self) -> bool {
        matches!(&self.doer, Doer::Agent(agent) if agent.is_rerun())
    }

    /// Why it failed, when what it said is recognized.
    pub(super) fn cause(&self, said: &str) -> Option<Note> {
        match self.doer {
            Doer::Account(_) => cause::of_claude(&self.helper_name, said),
            Doer::Agent(_) => cause::of_agent(&self.helper_name, said),
        }
    }

    /// Like [`Self::cause`] for a one-line "success" result, which may well be a report.
    pub(super) fn cause_of_line(&self, said: &str) -> Option<Note> {
        match self.doer {
            Doer::Account(_) => cause::of_claude_line(&self.helper_name, said),
            Doer::Agent(_) => cause::of_agent(&self.helper_name, said),
        }
    }

    pub(super) fn no_conversation(&self) -> Note {
        match self.doer {
            Doer::Account(_) => Note::NoConversation,
            Doer::Agent(_) => Note::AgentNoConversation {
                agent: self.helper_name.clone(),
            },
        }
    }

    /// The error it reported: its first line, or a custom program's last.
    pub(super) fn reported_error(&self, text: &str) -> Note {
        let line = if self.can_rerun() {
            text.lines().rev().find(|line| !line.trim().is_empty())
        } else {
            text.lines().next()
        };
        let line = stream::clean(line.unwrap_or_default(), 300);
        match self.doer {
            Doer::Account(_) => Note::ReportedError { line },
            Doer::Agent(_) => Note::AgentReportedError {
                agent: self.helper_name.clone(),
                line,
            },
        }
    }

    pub(super) fn no_report(&self, code: String, reason: Option<String>) -> Note {
        match self.doer {
            Doer::Account(_) => Note::NoReport { code, reason },
            Doer::Agent(_) => Note::AgentNoReport {
                agent: self.helper_name.clone(),
                code,
                reason,
            },
        }
    }
}

/// The task as its run sees it, read once at the start.
pub(super) async fn load(team: &Team, id: &str) -> Result<Task, Box<Ended>> {
    let invalid = || Box::new(Ended::new(TeamJobState::Failed, Note::InvalidFolder));
    let (job, repository, base, session, kept_task, origin, handed, asked, chosen_for) = {
        let board = team.board();
        let entry = board.get(id).ok_or_else(invalid)?;
        (
            entry.job.clone(),
            entry.repository().ok_or_else(invalid)?,
            entry.base.clone(),
            entry.session.clone(),
            entry.task.clone(),
            entry.order.origin_cwd.clone(),
            (entry.handed_from.clone(), entry.handed_pack.clone()),
            Choice {
                model: entry.order.model.clone(),
                effort: entry.order.effort.clone(),
            },
            entry.choice_for.clone(),
        )
    };
    let brief = team.brief_of(&job, handed).await;
    let base_folder = origin
        .map(PathBuf::from)
        .filter(|origin| origin.starts_with(&repository))
        .unwrap_or_else(|| repository.clone());
    let (leader, helper, agent) = (job.leader, job.helper, job.agent.clone());
    let read = team
        .store
        .call(move |store| {
            let helper = helper.map(|helper| store.instance(helper)).transpose()?;
            let agent = agent
                .as_deref()
                .map(|agent| store.host_agent(agent))
                .transpose()?;
            Ok((store.instance(leader)?, helper.flatten(), agent.flatten()))
        })
        .await;
    let Ok((leader_found, helper_found, agent_found)) = read else {
        return Err(invalid());
    };
    let doer = match (job.helper, agent_found.and_then(Agent::from_record)) {
        (Some(helper), _) => Doer::Account(helper),
        (None, Some(agent)) => Doer::Agent(agent),
        (None, None) => {
            return Err(Box::new(Ended::new(
                TeamJobState::Failed,
                Note::AgentDidNotStart {
                    agent: job.helper_name.clone(),
                    problem: "it is no longer registered".into(),
                },
            )));
        }
    };
    let leader_name = leader_found.map_or_else(
        || leader.to_string(),
        |instance| instance.name.as_str().to_owned(),
    );
    // An agent's worktree is made in an account of its team that can change the folder now,
    // whoever handed the task out.
    let (git, git_name) = match &doer {
        Doer::Agent(agent) if super::roles::place::is_team_owned(&job) => team
            .git_account(id, &agent.name)
            .await
            .map_err(|note| Box::new(Ended::new(TeamJobState::Failed, note)))?,
        _ => (leader, leader_name.clone()),
    };
    let (model, effort) = choose(team, id, &job, &doer, &asked, chosen_for).await;
    let (helper_name, helper_slug) = match (&doer, helper_found) {
        (Doer::Account(_), Some(instance)) => (
            instance.name.as_str().to_owned(),
            super::naming::slug(instance.name.as_str(), &instance.slot.command()),
        ),
        (Doer::Agent(agent), _) => (
            agent.name.clone(),
            super::naming::slug(&agent.name, &agent.id),
        ),
        (Doer::Account(helper), None) => (helper.to_string(), helper.to_string()),
    };
    Ok(Task {
        leader,
        leader_name,
        git,
        git_name,
        doer,
        helper_name,
        helper_slug,
        branch: job.branch,
        worktree: PathBuf::from(job.worktree),
        repository,
        base_folder,
        base,
        session,
        model,
        effort,
        origin: format!("team:{id}"),
        kept_task,
        brief,
    })
}

/// The model and effort this run starts on: a team's task chooses them again now
/// (`roles::choice`), and holds them until its worker says what it runs on; any other keeps
/// what it holds.
async fn choose(
    team: &Team,
    id: &str,
    job: &cm_proto::TeamJob,
    doer: &Doer,
    asked: &Choice,
    chosen_for: Option<WorkerKey>,
) -> (Option<String>, Option<String>) {
    let worker = match doer {
        Doer::Account(account) => WorkerKey::Account(*account),
        Doer::Agent(agent) => WorkerKey::Agent(agent.id.clone()),
    };
    let carried = (chosen_for.as_ref() == Some(&worker)).then(|| Choice {
        model: job.model.clone(),
        effort: job.effort.clone(),
    });
    let Some(chosen) = team.run_choice(job, doer, asked, carried).await else {
        return (job.model.clone(), job.effort.clone());
    };
    let kept = chosen.clone();
    team.change(id, true, move |entry| {
        entry.job.model = kept.model;
        entry.job.effort = kept.effort;
        entry.choice_for = Some(worker);
    })
    .await;
    (chosen.model, chosen.effort)
}

impl Team {
    /// What a member of a team reads about its place, for a task of a team.
    async fn brief_of(
        &self,
        job: &cm_proto::TeamJob,
        (taken_from, handoff): (
            Option<(String, Option<cm_proto::TeamHandoverCause>)>,
            Option<String>,
        ),
    ) -> Option<super::roles::duty::Brief> {
        let (team_id, role_id) = super::roles::place::role_of(job)?;
        let team = self.role_team(team_id).await?;
        let role = team.roles.iter().find(|role| role.id == role_id)?;
        let memory = self.team_memory(team_id).await.map(|memory| memory.text);
        let team_name = self.team_name(&team).await;
        Some(super::roles::duty::Brief {
            team: team_name,
            role: super::roles::duty::role_name(role),
            duty: super::roles::duty::role_duty(role),
            memory,
            taken_from,
            handoff,
            work: job.place.as_ref().and_then(|place| place.work.clone()),
        })
    }
}

impl Team {
    /// A team's name as its members read it: the person's, or for a team made from an
    /// account's old 協作 and not named since, «Work's team», as the app shows it.
    pub(in crate::team) async fn team_name(&self, team: &cm_proto::Team) -> String {
        if let Some(name) = &team.name {
            return name.clone();
        }
        let account = match team.from_account {
            Some(account) => self
                .store
                .call(move |store| store.instance(account))
                .await
                .ok()
                .flatten()
                .map(|instance| instance.name.as_str().to_owned()),
            None => None,
        };
        account.map_or_else(
            || "the team".to_owned(),
            |account| crate::teams::account::team_name(cm_model::Language::En, &account),
        )
    }
}
