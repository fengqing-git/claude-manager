//! A task run by an agent on this computer. Git runs in the main account's Linux (for a team's
//! task, an account of the team that can change the folder: `roles::git_account`), which
//! sees the same repository: it makes the worktree and reads the branch. The agent works in
//! the worktree's path on this computer, as the user, with the user's login environment.

use std::sync::Arc;

use cm_proto::{HostAgentKind, TeamJobState};
use tokio::sync::watch;

use super::command::{self, Choice, Turn};
use super::process::Launch;
use super::{Agent, codex, identity, program};
use crate::team::Team;
use crate::team::board::Wish;
use crate::team::git::Git;
use crate::team::live::{attach, feed, token};
use crate::team::naming;
use crate::team::note::Note;
use crate::team::output::Parser;
use crate::team::prompt::{self, Assignment};
use crate::team::report;
use crate::team::runner::{self, Doer, Ended, Guard, Run, Task};
use crate::team::supervise::supervise;

pub(in crate::team) async fn drive(
    team: &Arc<Team>,
    id: &str,
    mut task: Task,
    run: Run,
    wish: &mut watch::Receiver<Wish>,
) -> Ended {
    let Doer::Agent(agent) = &task.doer else {
        return Ended::new(TeamJobState::Failed, Note::InvalidFolder);
    };
    let agent = agent.clone();
    let is_fresh = run.is_fresh();
    // Git runs in the main account's Linux (for a team's task, an account of the team that can
    // change the folder); a resume from the app may need it started.
    let prepared = runner::preparing(team.linux.prepare(task.git), wish, &run, is_fresh).await;
    match prepared {
        Err(Guard::Stop(stop)) => return run.stopped(stop),
        Err(Guard::Pause) => return run.paused(),
        Ok(Err(problem)) => {
            return run.early(Ended::new(
                TeamJobState::Failed,
                Note::HelperDidNotStart {
                    helper: task.git_name.clone(),
                    problem,
                },
            ));
        }
        Ok(Ok(())) => {}
    }
    let git = Git {
        linux: team.linux.as_ref(),
        account: task.git,
        origin: task.origin.clone(),
    };
    let base = match &run.requested_base {
        Some(base) => {
            let placing = async {
                let base = team.start_from(id, base).await;
                crate::team::worktrees::place(team, id, &task, &git, &base).await
            };
            // Its own limits, not the start's: it may wait for another task's worktree.
            match runner::guarded(placing, wish, true).await {
                Err(Guard::Stop(stop)) => return run.stopped(stop),
                Err(Guard::Pause) => return run.paused(),
                Ok(Err(problem)) => {
                    let note = crate::team::cause::of_branch(&task.git_name, problem);
                    return Ended::new(TeamJobState::Failed, note);
                }
                Ok(Ok(placed)) => {
                    task.branch = placed.branch;
                    task.worktree = placed.worktree;
                    placed.commit
                }
            }
        }
        None => task.base.clone(),
    };
    // A clean-up that stopped part way left its files aside: back before it works there.
    if let Err(note) = team
        .recover_worktree(&git, &task.repository, &task.worktree)
        .await
    {
        return Ended::new(TeamJobState::Failed, note);
    }
    let (program_path, worktree) = (agent.program.clone(), task.worktree.clone());
    let problem = tokio::task::spawn_blocking(move || {
        if let Some(problem) = program::problem(&program_path) {
            return Some(problem.text(cm_model::Language::En));
        }
        (!worktree.is_dir()).then(|| "the task's worktree is missing".to_owned())
    })
    .await
    .unwrap_or_else(|_| Some("it could not be checked".to_owned()));
    if let Some(problem) = problem {
        return run.early(Ended::new(
            TeamJobState::Failed,
            Note::AgentDidNotStart {
                agent: agent.name.clone(),
                problem,
            },
        ));
    }
    let worktree = task.worktree.display().to_string();
    // Claude Code and Codex reach the main account through `cm team-task`.
    let can_message = team.computer.cm().is_some()
        && matches!(agent.kind, HostAgentKind::ClaudeCode | HostAgentKind::Codex)
        && agent.cli.is_none();
    let template = prompt::template(&task.repository).await;
    let instructions = prompt::agent_instructions(
        &Assignment {
            leader: &task.leader_name,
            helper: &agent.name,
            branch: &task.branch,
            worktree: &worktree,
            base: &base,
            template: template.as_deref(),
        },
        can_message,
    );
    let instructions = match &task.brief {
        Some(brief) => format!("{instructions}\n\n{}", brief.sections()),
        None => instructions,
    };
    let previous = if !is_fresh && agent.is_rerun() {
        team.report(id).await.map(|text| report::returned(&text))
    } else {
        None
    };
    let session = if agent.is_rerun() {
        None
    } else {
        task.session.as_deref()
    };
    // Claude Code takes images inside its message; Codex as arguments when it resumes; the
    // others open the files the message names.
    let message_id = run.carried.first().cloned().unwrap_or_else(|| token("m"));
    let (message, image_files) = if agent.kind == HostAgentKind::ClaudeCode || run.images.is_empty()
    {
        (run.input.clone(), Vec::new())
    } else {
        let images: Vec<_> = run.images.iter().collect();
        let paths = feed::saved(&task, &message_id, &images).await;
        if agent.kind == HostAgentKind::Codex && session.is_some() {
            (run.input.clone(), paths)
        } else {
            (attach::naming_files(&run.input, &paths), Vec::new())
        }
    };
    let turn = match (&run.requested_base, &task.kept_task) {
        (Some(_), _) => Turn::Fresh { task: &run.input },
        (None, kept) => Turn::Again {
            session,
            message: &message,
            task: kept.as_deref().filter(|_| agent.is_rerun()),
            previous: previous.as_deref(),
            images: &image_files,
        },
    };
    // The task's own choice, made when it was handed over.
    let choice = Choice {
        model: task.model.as_deref(),
        effort: task.effort.as_deref(),
    };
    // Removed once the run ends.
    let written = match agent.cli.filter(|cli| cli.is_written()) {
        Some(_) => {
            let text = command::text(agent.kind, &turn, &instructions);
            match write_text(team, &task, id, text).await {
                Ok(file) => Some(file),
                Err(error) => {
                    return run.early(Ended::new(
                        TeamJobState::Failed,
                        Note::AgentDidNotStart {
                            agent: agent.name.clone(),
                            problem: crate::team::stream::clean(&error.to_string(), 200),
                        },
                    ));
                }
            }
        }
        None => None,
    };
    let shown = written.as_deref().map(cm_platform::without_verbatim_prefix);
    let grant = match team.grant_task_tools(id) {
        Ok(grant) => grant,
        Err(problem) => {
            return run.early(Ended::new(
                TeamJobState::Failed,
                Note::AgentDidNotStart {
                    agent: agent.name.clone(),
                    problem,
                },
            ));
        }
    };
    let cm = team.computer.cm().map(|cm| {
        cm_platform::without_verbatim_prefix(cm)
            .display()
            .to_string()
    });
    let tools = cm
        .as_deref()
        .filter(|_| can_message)
        .map(|cm| command::TaskTools {
            cm,
            job: id,
            token: &grant,
        });
    let (args, input) = command::launch(
        &agent,
        choice,
        &turn,
        &instructions,
        &worktree,
        shown.as_deref(),
        tools,
    );
    let mut env = team.computer.environment().await;
    if !has_identity(team, &git, &task, &env).await {
        env.extend(naming::git_identity(&agent.name, &task.helper_slug));
    }
    if let Some(cli) = agent.cli {
        cli.environment(&mut env, &task.worktree);
    }
    let launch = Launch {
        program: agent.program.clone(),
        args,
        env,
        cwd: task.worktree.clone(),
        verbatim: None,
    };
    let process = match team.computer.spawn(&launch) {
        Ok(process) => process,
        Err(error) => {
            return run.early(Ended::new(
                TeamJobState::Failed,
                Note::AgentDidNotStart {
                    agent: agent.name.clone(),
                    problem: crate::team::stream::clean(&error.to_string(), 200),
                },
            ));
        }
    };
    tracing::info!(
        job = id,
        kind = agent.what(),
        "an agent on this computer started on a task"
    );
    if is_fresh {
        runner::working(team, id).await;
    }
    let feed = if agent.kind == HostAgentKind::ClaudeCode {
        let (line, words) = feed::claude_line(&task, &message_id, &input, &run.images).await;
        feed::Feed::Live { line, words }
    } else {
        feed::Feed::Text(input)
    };
    let mut ended = supervise(team, id, &task, process, feed, Parser::of(agent.kind), wish).await;
    if agent.kind == HostAgentKind::Codex {
        after_refusal(team, id, &agent, &task, &mut ended).await;
    }
    runner::read_branch(id, &git, &task, &base, wish, &mut ended).await;
    ended
}

/// A run that failed because Codex refused its model: the model is no longer offered for
/// the agent, the note says so, and the task takes the agent's defaults for a reply.
async fn after_refusal(team: &Team, id: &str, agent: &Agent, task: &Task, ended: &mut Ended) {
    if ended.state != TeamJobState::Failed {
        return;
    }
    let said = ended.report.as_deref().or(match &ended.note {
        Some(Note::AgentReportedError { line, .. }) => Some(line.as_str()),
        Some(Note::AgentNoReport {
            reason: Some(reason),
            ..
        }) => Some(reason.as_str()),
        _ => None,
    });
    let Some(refusal) = said.and_then(codex::refusal) else {
        return;
    };
    let Some(model) = task.model.clone().or(refusal.model) else {
        return;
    };
    team.refuse_model(agent, &model);
    tracing::info!(
        job = id,
        model = %model,
        "codex refused a task's model, which is no longer offered"
    );
    // Without a model of its own, the run took the agent's own default: that was refused.
    let was_default = task.model.is_none();
    let (instead, effort) = match team.default_model(agent) {
        Some(model) => (Some(model), agent.effort.clone()),
        None if was_default => {
            let usable = team
                .models_of(agent.kind, &agent.program, false)
                .await
                .unwrap_or_default();
            match super::options::pick_usable(&usable, task.effort.as_deref()) {
                Some((model, effort)) => (Some(model), effort),
                None => (None, task.effort.clone()),
            }
        }
        None => (None, agent.effort.clone()),
    };
    let next = instead.clone();
    team.change(id, false, move |entry| {
        entry.job.model = next;
        entry.job.effort = effort;
    })
    .await;
    ended.note = Some(Note::AgentModelRefused {
        agent: agent.name.clone(),
        model,
        reason: refusal.reason,
        instead,
        was_default,
    });
}

/// Whether git, as the agent runs it, knows who commits: the repository's own setting
/// (asked in the main account's Linux) or the user's global one on this computer.
async fn has_identity(team: &Team, git: &Git<'_>, task: &Task, env: &[(String, String)]) -> bool {
    let has_variable = env.iter().any(|(name, value)| {
        matches!(name.as_str(), "GIT_AUTHOR_EMAIL" | "EMAIL") && !value.is_empty()
    });
    if has_variable || git.has_local_identity(&task.worktree).await {
        return true;
    }
    let home = team.computer.home().to_owned();
    let xdg = env
        .iter()
        .find(|(name, _)| name == "XDG_CONFIG_HOME")
        .map(|(_, value)| value.clone());
    tokio::task::spawn_blocking(move || identity::has_global_email(&home, xdg.as_deref()))
        .await
        .unwrap_or(false)
}

/// The run's text in a file of its own in the main account's folder, for a catalog CLI that
/// takes it as an argument where the command line has no room for it; removed when dropped.
async fn write_text(
    team: &Team,
    task: &Task,
    id: &str,
    text: String,
) -> std::io::Result<tempfile::TempPath> {
    let folder = team
        .task_folder(id)
        .unwrap_or_else(|| crate::team::report::folder(&team.instances, task.leader));
    let prefix = format!("{id}-task-");
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&folder)?;
        let mut file = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(".md")
            .tempfile_in(&folder)?;
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.as_file().sync_all()?;
        // The CLI opens it by name: only the path is kept, not an open handle.
        Ok(file.into_temp_path())
    })
    .await
    .map_err(std::io::Error::other)?
}

/// Keeps the task of an agent without a conversation to continue (a custom program or a
/// catalog CLI): it runs it again.
pub(in crate::team) fn kept_task(kind: HostAgentKind, task: &str) -> Option<String> {
    super::is_rerun(kind).then(|| task.to_owned())
}
