//! A task run by another account: it gets the task's folder if it does not have it to change
//! (`share`), its Linux comes up, a new task gets its worktree there, and `claude -p` works in
//! it.

use std::sync::Arc;

use cm_proto::{Program, TeamJobState};
use tokio::sync::watch;

use super::Team;
use super::board::Wish;
use super::git::Git;
use super::live::{feed, token};
use super::naming;
use super::note::Note;
use super::output::Parser;
use super::prompt::{self, Assignment};
use super::runner::{self, Ended, Guard, Run, Task};
use super::supervise::supervise;

pub(super) async fn drive(
    team: &Arc<Team>,
    id: &str,
    mut task: Task,
    run: Run,
    wish: &mut watch::Receiver<Wish>,
) -> Ended {
    let runner::Doer::Account(helper) = task.doer else {
        return Ended::new(TeamJobState::Failed, Note::InvalidFolder);
    };
    let is_fresh = run.is_fresh();
    // Before Linux comes up, so a stopped account starts with the folder.
    let sharing =
        async { Ok::<_, String>(team.share_with_helper(id, helper, &task.helper_name).await) };
    match runner::preparing(sharing, wish, &run, is_fresh).await {
        Err(Guard::Stop(stop)) => return run.stopped(stop),
        Err(Guard::Pause) => return run.paused(),
        Ok(Err(problem)) => {
            let note = Note::FolderNotShared {
                helper: task.helper_name.clone(),
                problem: Some(problem),
            };
            return run.early(Ended::new(TeamJobState::Failed, note));
        }
        Ok(Ok(Err(note))) => return run.early(Ended::new(TeamJobState::Failed, note)),
        Ok(Ok(Ok(()))) => {}
    }
    let prepared = runner::preparing(team.linux.prepare(helper), wish, &run, is_fresh).await;
    match prepared {
        Err(Guard::Stop(stop)) => return run.stopped(stop),
        Err(Guard::Pause) => return run.paused(),
        Ok(Err(problem)) => {
            return run.early(Ended::new(
                TeamJobState::Failed,
                Note::HelperDidNotStart {
                    helper: task.helper_name.clone(),
                    problem,
                },
            ));
        }
        Ok(Ok(())) => {}
    }
    // From now on the helper's Linux may hold what this task left running.
    team.mark_helper(helper);
    let git = Git {
        linux: team.linux.as_ref(),
        account: helper,
        origin: task.origin.clone(),
    };
    let base = match &run.requested_base {
        Some(base) => {
            let placing = async {
                let base = team.start_from(id, base).await;
                super::worktrees::place(team, id, &task, &git, &base).await
            };
            // Its own limits, not the start's: it may wait for another task's worktree.
            match runner::guarded(placing, wish, true).await {
                Err(Guard::Stop(stop)) => return run.stopped(stop),
                Err(Guard::Pause) => return run.paused(),
                Ok(Err(problem)) => {
                    let note = super::cause::of_branch(&task.helper_name, problem);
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
    let template = prompt::template(&task.repository).await;
    let args = arguments(&task, &base, !is_fresh, template.as_deref());
    // Whoever goes on with a handed-over branch commits as itself.
    let env = if git.has_identity(&task.worktree).await {
        Vec::new()
    } else {
        naming::git_identity(&task.helper_name, &task.helper_slug)
    };
    let grant = match team.grant_task_tools(id) {
        Ok(grant) => grant,
        Err(problem) => {
            return run.early(Ended::new(
                TeamJobState::Failed,
                Note::ClaudeDidNotStart {
                    helper: task.helper_name.clone(),
                    problem,
                },
            ));
        }
    };
    let opened = team.linux.open(
        helper,
        Program::Claude { args },
        task.worktree.clone(),
        env,
        task.origin.clone(),
        Some(Team::task_server(id, &grant)),
    );
    let process = match runner::preparing(opened, wish, &run, is_fresh).await {
        Err(Guard::Stop(stop)) => return run.stopped(stop),
        Err(Guard::Pause) => return run.paused(),
        Ok(Err(problem)) => {
            return run.early(Ended::new(
                TeamJobState::Failed,
                Note::ClaudeDidNotStart {
                    helper: task.helper_name.clone(),
                    problem,
                },
            ));
        }
        Ok(Ok(process)) => process,
    };
    if is_fresh {
        runner::working(team, id).await;
    }
    let message = run.carried.first().cloned().unwrap_or_else(|| token("m"));
    let (line, words) = feed::claude_line(&task, &message, &run.input, &run.images).await;
    let mut ended = supervise(
        team,
        id,
        &task,
        process,
        feed::Feed::Live { line, words },
        Parser::account_claude(),
        wish,
    )
    .await;
    if matches!(ended.note, Some(Note::ToolsMissing { .. })) {
        // Stopped before it worked: a message it was to read waits for the next try.
        ended = run.early(ended);
    }
    runner::read_branch(id, &git, &task, &base, wish, &mut ended).await;
    ended
}

fn arguments(task: &Task, base: &str, is_resumed: bool, template: Option<&str>) -> Vec<String> {
    let worktree =
        runner::guest(&task.worktree).unwrap_or_else(|_| task.worktree.display().to_string());
    let mut args: Vec<String> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--permission-mode",
        "bypassPermissions",
        // stream-json input keeps stdin open for the messages the user sends meanwhile, and
        // Claude Code says when it took each one.
        "--input-format",
        "stream-json",
        "--replay-user-messages",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    // For when the account's organization turns bypassPermissions off.
    args.push(run_settings(&worktree));
    // Its list's `default` is its own setting.
    if let Some(model) = task
        .model
        .as_ref()
        .filter(|model| *model != super::models::CLAUDE_DEFAULT)
    {
        args.extend(["--model".to_owned(), model.clone()]);
    }
    if let Some(effort) = &task.effort {
        args.extend(["--effort".to_owned(), effort.clone()]);
    }
    if is_resumed && let Some(session) = &task.session {
        args.extend(["--resume".to_owned(), session.clone()]);
    }
    let instructions = prompt::instructions(&Assignment {
        leader: &task.leader_name,
        helper: &task.helper_name,
        branch: &task.branch,
        worktree: &worktree,
        base,
        template,
    });
    let instructions = match &task.brief {
        Some(brief) => format!("{instructions}\n\n{}", brief.sections()),
        None => instructions,
    };
    args.extend(["--append-system-prompt".to_owned(), instructions]);
    args
}

/// Characters that a path cannot carry inside a permission rule: rule syntax and glob.
const RULE_BREAKERS: &[char] = &[
    '(', ')', '*', '?', '[', ']', '{', '}', '\\', '!', '\n', '\r',
];

/// This run's own settings (`--settings`), which only matter when the account's organization
/// disables bypassPermissions (`permissions.disableBypassPermissionsMode`): Claude Code then
/// falls back to `defaultMode`, so the helper still edits in its worktree without asking
/// (`acceptEdits` covers the working folder, and file-system commands in it), the edit tools
/// are allowed under the worktree by rule even if the organization sets another mode, and it
/// can commit its work. Anything else that would ask is refused, as nobody answers in `-p`.
/// Bash is not opened further: a permission rule cannot keep a command inside a folder.
fn run_settings(worktree: &str) -> String {
    let mut allow = Vec::new();
    if worktree.starts_with('/') && !worktree.contains(RULE_BREAKERS) {
        // `//` starts an absolute path in Claude Code's file rules.
        let folder = worktree.trim_end_matches('/');
        allow.push(format!("Edit(/{folder}/**)"));
    }
    allow.extend([
        "Bash(git add:*)".to_owned(),
        "Bash(git commit:*)".to_owned(),
    ]);
    let settings = serde_json::json!({
        "permissions": {
            "defaultMode": "acceptEdits",
            "allow": allow,
        },
    });
    // The `=` form: Claude Code's options of this kind take any number of values otherwise.
    format!("--settings={settings}")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::run_settings;

    fn settings(worktree: &str) -> Value {
        let flag = run_settings(worktree);
        serde_json::from_str(flag.strip_prefix("--settings=").unwrap()).unwrap()
    }

    #[test]
    fn a_run_may_edit_and_commit_in_its_worktree_when_bypass_is_off() {
        assert_eq!(
            settings("/Users/me/Claude Manager/Demo/.claude/worktrees/cm-demo1-t7k2a/"),
            json!({"permissions": {
                "defaultMode": "acceptEdits",
                "allow": [
                    "Edit(//Users/me/Claude Manager/Demo/.claude/worktrees/cm-demo1-t7k2a/**)",
                    "Bash(git add:*)",
                    "Bash(git commit:*)",
                ],
            }})
        );
    }

    #[test]
    fn a_worktree_that_would_break_the_rule_gets_none() {
        for odd in [
            "/a/b(c)",
            "/a/*",
            "/a/[x]",
            "relative/path",
            "/a/b\\c",
            "/a\nb",
        ] {
            let allow = settings(odd)["permissions"]["allow"].clone();
            assert_eq!(
                allow,
                json!(["Bash(git add:*)", "Bash(git commit:*)"]),
                "{odd}"
            );
        }
    }
}
