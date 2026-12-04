//! Merging and closing a task. Nothing else moves it on meanwhile, and a message that comes then
//! is not lost with it: the task goes on with it instead.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewClosed, CrewClosedHow, CrewEventKind, CrewMerge, CrewMergeResult, CrewTask,
    CrewTaskState, CrewWorkspace,
};
use jiff::Timestamp;

use super::By;
use crate::crew::Crew;
use crate::crew::board::state::{Event, Refused};
use crate::crew::git::{Cleaned, Keeping, Merged, TaskGit};
use crate::crew::persist::{refused, task_not_found};

// The app and the phones read it (`mergeNotes.json`).
const GOES_ON: &str = "a message came for it meanwhile: it goes on with that";

/// A task held to be merged or closed, until this goes.
struct Claim<'a> {
    crew: &'a Crew,
    id: &'a str,
    /// What it had not read by then, which goes with it.
    known: Vec<String>,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.crew.edit(self.id, |task| task.live.is_closing = false);
        self.crew.kick();
    }
}

/// How a closing ended.
enum Ended {
    Closed,
    /// Not closed: a message came for it.
    GoesOn,
}

impl Crew {
    pub(super) fn not_closing(&self, id: &str) -> Result<(), ApiError> {
        if self.edit(id, |task| task.live.is_closing) == Some(true) {
            return Err(refused(&Refused(
                "the task is being merged or closed now; look at it again in a moment",
            )));
        }
        Ok(())
    }

    /// Holds a task whose state is one of `states`, its run ended.
    async fn claim<'a>(
        self: &'a Arc<Self>,
        id: &'a str,
        states: &[CrewTaskState],
    ) -> Result<Claim<'a>, ApiError> {
        self.must_be_open(id).await?;
        self.not_closing(id)?;
        let known = self
            .edit(id, |task| {
                if task.is_read_only {
                    return Err(Refused(
                        "the task is a record from before 協作 was rewritten and can only be read",
                    ));
                }
                let state = task.state;
                if !states.contains(&state) {
                    return Err(Refused(match state {
                        CrewTaskState::Working => {
                            "it still works; stop it first, or wait until it is done"
                        }
                        CrewTaskState::Asking => {
                            "it waits for an answer; answer or stop it first"
                        }
                        CrewTaskState::Waiting => "it has not finished; stop it first",
                        _ => "it cannot be merged or closed now",
                    }));
                }
                if state == CrewTaskState::Done && !task.live.unread.is_empty() {
                    return Err(Refused(
                        "there are messages it has not read; send it one more to have it go on with them",
                    ));
                }
                task.live.is_closing = true;
                Ok(task
                    .live
                    .unread
                    .iter()
                    .map(|message| message.id.clone())
                    .collect::<Vec<_>>())
            })
            .ok_or_else(|| task_not_found(id))?
            .map_err(|error| refused(&error))?;
        let claim = Claim {
            crew: self,
            id,
            known,
        };
        // Nothing writes in its worktree from here on.
        if !self.end_run(id).await {
            return Err(refused(&Refused(
                "its program has not ended yet; try again in a moment",
            )));
        }
        Ok(claim)
    }

    /// Takes tasks' work into their goals' branches, one by one in the order given.
    pub(in crate::crew) async fn merge_tasks_by(
        self: &Arc<Self>,
        ids: &[String],
        by: By,
    ) -> Result<Vec<CrewMerge>, ApiError> {
        let mut merges = Vec::with_capacity(ids.len());
        for id in ids {
            merges.push(self.merge_task(id, by).await?);
        }
        Ok(merges)
    }

    async fn merge_task(self: &Arc<Self>, id: &str, by: By) -> Result<CrewMerge, ApiError> {
        self.must_be_open(id).await?;
        let stopped = if self.is_closing() {
            Some("Claude Manager is closing; nothing merges now")
        } else if self.state().paused.is_some() {
            Some("all work is paused; nothing merges until it is resumed")
        } else {
            None
        };
        if let Some(reason) = stopped {
            return self.merge_refused(id, reason.to_owned()).await;
        }
        let claim = match self
            .claim(id, &[CrewTaskState::Done, CrewTaskState::Stopped])
            .await
        {
            Ok(claim) => claim,
            Err(error) => return self.merge_refused(id, error.message).await,
        };
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Err(task_not_found(id));
        };
        let goal = self.goal_git(&task.goal)?;
        let merged = self.repos.merge(goal, TaskGit::of(&task)).await;
        self.goal_changed(&task.goal).await;
        let (how, result, commit, cleaned) = match merged {
            Ok(Merged::Done { commit, cleaned }) => (
                CrewClosedHow::Merged,
                CrewMergeResult::Merged,
                Some(commit),
                cleaned,
            ),
            Ok(Merged::Nothing(cleaned)) => (
                CrewClosedHow::Accepted,
                CrewMergeResult::Nothing,
                None,
                cleaned,
            ),
            Ok(Merged::Conflict(files)) => {
                self.note(
                    id,
                    CrewEventKind::MergeConflict,
                    Some(by.speaker()),
                    Some(files.join(", ")),
                )
                .await;
                drop(claim);
                return self
                    .merged(id, CrewMergeResult::Conflict, files, None)
                    .await;
            }
            Err(problem) => {
                drop(claim);
                return self.merge_refused(id, problem).await;
            }
        };
        let kept = cleaned.kept.clone();
        let ended = self.close_as(&claim, how, commit, by, cleaned).await?;
        drop(claim);
        let reason = match ended {
            Ended::Closed => kept,
            Ended::GoesOn => Some(GOES_ON.to_owned()),
        };
        self.merged(id, result, Vec::new(), reason).await
    }

    async fn merged(
        &self,
        id: &str,
        result: CrewMergeResult,
        files: Vec<String>,
        reason: Option<String>,
    ) -> Result<CrewMerge, ApiError> {
        Ok(CrewMerge {
            task: self.task_view(id).await?,
            result,
            files,
            reason,
        })
    }

    async fn merge_refused(&self, id: &str, reason: String) -> Result<CrewMerge, ApiError> {
        self.merged(id, CrewMergeResult::Refused, Vec::new(), Some(reason))
            .await
    }

    /// Ends a task without merging it; its worktree goes, with its branch when discarded.
    pub(in crate::crew) async fn close_task_by(
        self: &Arc<Self>,
        id: &str,
        how: CrewClosedHow,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        if how == CrewClosedHow::Merged {
            return Err(crate::crew::directory::validate::invalid(
                "how",
                "invalid",
                "merge the task instead; close it as accepted, kept or discarded",
            ));
        }
        let states = [
            CrewTaskState::Done,
            CrewTaskState::Stopped,
            CrewTaskState::Waiting,
        ];
        let claim = self.claim(id, &states).await?;
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Err(task_not_found(id));
        };
        let cleaned = if task.branch.is_some() && task.workspace == CrewWorkspace::Own {
            let keeping = if how == CrewClosedHow::Discarded {
                Keeping::Nothing
            } else {
                Keeping::Branch
            };
            let goal = self.goal_git(&task.goal)?;
            match self.repos.clean(goal, TaskGit::of(&task), keeping).await {
                Ok(cleaned) => cleaned,
                Err(problem) => {
                    // The task is closed either way; what is left is said, and tried again.
                    tracing::warn!(task = id, "could not clean up a closed task");
                    Cleaned {
                        is_gone: false,
                        kept: Some(problem),
                    }
                }
            }
        } else {
            Cleaned::GONE
        };
        self.close_as(&claim, how, None, by, cleaned).await?;
        drop(claim);
        self.task_view(id).await
    }

    /// The tasks that wait for `id`, which its lead discarded: its answer says so.
    pub(in crate::crew) fn left_waiting(&self, id: &str) -> Vec<String> {
        self.knows_stuck(Some(id))
    }

    /// Closes the claimed task, unless a message came for it since.
    async fn close_as(
        self: &Arc<Self>,
        claim: &Claim<'_>,
        how: CrewClosedHow,
        commit: Option<String>,
        by: By,
        Cleaned { is_gone, kept }: Cleaned,
    ) -> Result<Ended, ApiError> {
        let id = claim.id;
        let closed = CrewClosed {
            how,
            commit: commit.clone(),
            by: by.actor(),
            at: Timestamp::now(),
        };
        let known = &claim.known;
        let is_closed = self
            .edit(id, |task| {
                if is_gone {
                    task.worktree = None;
                }
                let is_new = |message: &crate::crew::board::Unread| !known.contains(&message.id);
                let goes_on = task.live.unread.iter().any(is_new);
                let next = if goes_on {
                    Event::Wait
                } else {
                    Event::Close(closed)
                };
                task.apply(next, Timestamp::now()).map(|()| !goes_on)
            })
            .ok_or_else(|| task_not_found(id))?
            .map_err(|error| refused(&error))?;
        if by == By::Lead {
            // Its answer names them.
            self.knows_stuck(Some(id));
        }
        self.keep(id).await;
        self.publish_dependents(id);
        let what = if how == CrewClosedHow::Merged {
            CrewEventKind::Merged
        } else {
            CrewEventKind::Closed
        };
        if is_closed || how == CrewClosedHow::Merged {
            let text = kept.clone().or(commit);
            self.note(id, what, Some(by.speaker()), text).await;
        }
        if !is_gone {
            if let Some(kept) = kept {
                self.note(id, CrewEventKind::Kept, None, Some(kept)).await;
            }
            self.sweeps.wake.notify_one();
        }
        if !is_closed {
            return Ok(Ended::GoesOn);
        }
        for message in known {
            self.forget_message(message).await;
        }
        self.kick();
        Ok(Ended::Closed)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    #[test]
    fn that_a_task_goes_on_is_said_as_the_app_reads_it() {
        assert_eq!(super::GOES_ON, crate::crew::git::merge_notes()["goesOn"]);
    }
}
