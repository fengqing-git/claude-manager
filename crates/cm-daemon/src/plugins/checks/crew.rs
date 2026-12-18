//! The crew's methods: the commands a task asks to run or runs, and what programs said when
//! they failed, are not a plugin's to read; a plugin neither says for the person that work not
//! merged may go, nor names a goal or has its pilot start anew; refreshing a dashboard runs the
//! person's command; a batch that has members work counts as a message for each of its tasks.
//! What a plugin does is recorded as that plugin's (`crew::asker`), and the daemon refuses it
//! what only the person decides.

use cm_plugin_channel::ApiError;
use cm_proto::method::{
    CrewBatchRun, CrewCloseTask, CrewDashboardGet, CrewOpenGoal, CrewRemoveWorktree,
    CrewUpdateGoal, Method, TeamDetectAgents,
};
use cm_proto::plugin_api::{RateGroup, Scope};
use cm_proto::{
    CrewBatchAction, CrewBatchOutcome, CrewClosedHow, CrewDigest, CrewEventKind, CrewGoal,
    CrewInbox, CrewInboxItem, CrewInboxKind, CrewLineup, CrewSent, CrewTask, CrewTaskDetail,
    CrewTaskPage, CrewWorker, DetectedHostAgent,
};
use serde_json::Value;

use super::{Call, cut, refused};

pub(super) fn cut_worker(worker: &mut CrewWorker) {
    worker.detail = None;
    if let Some(desktop) = &mut worker.desktop {
        desktop.detail = None;
    }
}

pub(super) fn cut_lineup(lineup: &mut CrewLineup) {
    lineup.workers.iter_mut().for_each(cut_worker);
}

/// A task without the commands it asks to run or runs, and without what programs said.
pub(super) fn cut_task(task: &mut CrewTask) {
    if let Some(question) = &mut task.question {
        question.command = None;
        // The script it runs is named in the command.
        question.script = None;
    }
    if let Some(activity) = &mut task.activity {
        activity.text = None;
    }
    if let Some(stop) = &mut task.stop {
        stop.detail = None;
    }
    task.last_tool = None;
    // A subagent's step names what it runs, as `last_tool` does.
    if let Some(agents) = &mut task.agents {
        for agent in &mut agents.items {
            agent.now = None;
        }
    }
}

/// An inbox's items without the commands to approve or that a hand-in runs, and without what
/// the board's threads say.
pub(super) fn cut_inbox(inbox: &mut CrewInbox) {
    inbox.items.iter_mut().for_each(cut_inbox_item);
}

fn cut_inbox_item(item: &mut CrewInboxItem) {
    item.detail = None;
    item.script = None;
    item.rule = None;
    // The board is not open to plugins: that a thread waits, not its opening post.
    if item.kind == CrewInboxKind::Thread {
        item.text = None;
    }
}

/// A goal without its rules: their values are commands and folders' whole paths.
pub(super) fn cut_goal(goal: &mut CrewGoal) {
    goal.rules.clear();
}

fn cut_detail(detail: &mut CrewTaskDetail) {
    cut_task(&mut detail.task);
    for event in &mut detail.history {
        // Their text is a command that was decided on, or what a program said.
        if matches!(
            event.what,
            CrewEventKind::Approved
                | CrewEventKind::Denied
                | CrewEventKind::Rested
                | CrewEventKind::Retried
                | CrewEventKind::Stopped
        ) {
            event.text = None;
        }
    }
    // A verifier's evidence is a command it ran and what that printed.
    if let Some(card) = &mut detail.report_card {
        for comment in &mut card.comments {
            comment.evidence = None;
        }
    }
}

pub(super) async fn workers(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(
        call.daemon(params).await?,
        |workers: &mut Vec<CrewWorker>| {
            workers.iter_mut().for_each(cut_worker);
        },
    )
}

pub(super) async fn tasks(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |page: &mut CrewTaskPage| {
        page.tasks.iter_mut().for_each(cut_task);
    })
}

pub(super) async fn task_detail(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_detail)
}

/// A method that answers with a task.
pub(super) async fn task(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_task)
}

/// `crew.send`: its receipt holds the task as it is now.
pub(super) async fn sent(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |sent: &mut CrewSent| {
        cut_task(&mut sent.task);
    })
}

pub(super) async fn inbox(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_inbox)
}

pub(super) async fn goals(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |goals: &mut Vec<CrewGoal>| {
        goals.iter_mut().for_each(cut_goal);
    })
}

/// A method that answers with a goal.
pub(super) async fn goal(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, cut_goal)
}

pub(super) async fn lineups(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(
        call.daemon(params).await?,
        |lineups: &mut Vec<CrewLineup>| {
            lineups.iter_mut().for_each(cut_lineup);
        },
    )
}

pub(super) async fn digest(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |digest: &mut CrewDigest| {
        digest.boss.iter_mut().for_each(cut_inbox_item);
    })
}

/// The program's name without the folders it is in, which name the computer's user.
fn program_name(program: &str) -> String {
    program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub(super) async fn detect_agents(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let ask = async {
        cut(
            call.daemon(params).await?,
            |agents: &mut Vec<DetectedHostAgent>| {
                for agent in agents {
                    agent.program = program_name(&agent.program);
                }
            },
        )
    };
    call.shared().answer(TeamDetectAgents::NAME, ask).await
}

pub(super) async fn remove_worktree(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<CrewRemoveWorktree>(&params)?.unmerged {
        return Err(refused(
            "keeps_work",
            Some("unmerged"),
            "only the person lets work that is not merged go",
        ));
    }
    call.daemon(params).await
}

/// Accepted or kept: a discarded task's branch goes with its work.
pub(super) async fn close_task(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<CrewCloseTask>(&params)?.how == CrewClosedHow::Discarded {
        return Err(refused(
            "keeps_work",
            Some("how"),
            "only the person lets work that is not merged go",
        ));
    }
    task(call, params).await
}

pub(super) async fn open_goal(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<CrewOpenGoal>(&params)?.anew {
        return Err(refused(
            "only_the_person",
            Some("anew"),
            "only the person has a pilot go on in a new conversation",
        ));
    }
    goal(call, params).await
}

/// A goal's title goes into what its pilot and members read as the person's, and its branch
/// is where all of its work lands: a plugin only archives it, or takes it out of the archive.
pub(super) async fn update_goal(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let update = super::params::<CrewUpdateGoal>(&params)?;
    if update.title.is_some() {
        return Err(refused(
            "only_the_person",
            Some("title"),
            "only the person names a goal",
        ));
    }
    if update.base.is_some() {
        return Err(refused(
            "only_the_person",
            Some("base"),
            "only the person chooses the branch a goal starts from",
        ));
    }
    goal(call, params).await
}

/// Each task a batch has work counts as a message to it would.
pub(super) async fn batch(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let batch = super::params::<CrewBatchRun>(&params)?;
    let has_work = matches!(
        batch.action,
        CrewBatchAction::Send | CrewBatchAction::Move | CrewBatchAction::Continue
    );
    if has_work {
        call.take_as_many(RateGroup::ChatSend, batch.tasks.len())?;
    }
    cut(
        call.daemon(params).await?,
        |outcomes: &mut Vec<CrewBatchOutcome>| {
            outcomes
                .iter_mut()
                .filter_map(|outcome| outcome.task.as_mut())
                .for_each(cut_task);
        },
    )
}

pub(super) async fn dashboard(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let query = super::params::<CrewDashboardGet>(&params)?;
    if query.refresh && !call.grant().has_scope(Scope::CrewWrite) {
        return Err(refused(
            "needs_crew_write",
            Some("refresh"),
            "refreshing runs the project's command, which needs crew.write",
        ));
    }
    call.daemon(params).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_lose_their_folders() {
        assert_eq!(program_name("/Users/someone/.local/bin/claude"), "claude");
        assert_eq!(program_name(r"C:\Users\someone\bin\codex.exe"), "codex.exe");
        assert_eq!(program_name("gemini"), "gemini");
    }
}
