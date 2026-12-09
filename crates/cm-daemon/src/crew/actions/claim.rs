//! Holding a task while it is merged, closed or its worktree is taken away: its run is ended
//! and nothing else moves it. A message that comes meanwhile is not lost with it: the task goes
//! on with it instead.

use std::sync::Arc;

use cm_proto::{ApiError, CrewTaskState, CrewWatchState};
use jiff::Timestamp;

use crate::crew::Crew;
use crate::crew::board::state::{Event, Refused};
use crate::crew::board::{Stage, Task, Unread};
use crate::crew::handin::is_pending;
use crate::crew::persist::{refused, task_not_found};

/// A task held to be merged or closed, until this goes.
pub(in crate::crew) struct Claim<'a> {
    crew: &'a Arc<Crew>,
    pub(super) id: &'a str,
    /// What it had not read by then, which goes with it.
    pub(super) known: Vec<String>,
}

impl Claim<'_> {
    /// Whether a message came for the task since it was taken; one left for later does not
    /// count.
    pub(in crate::crew) fn heard(&self, task: &Task) -> bool {
        let is_new =
            |message: &Unread| message.stage != Stage::Later && !self.known.contains(&message.id);
        task.live.unread.iter().any(is_new)
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        // Let go without being closed: what came for it meanwhile, it goes on with.
        let goes_on = self.crew.edit(self.id, |task| {
            task.live.is_closing = false;
            matches!(task.state, CrewTaskState::Done | CrewTaskState::Stopped)
                && !is_pending(task)
                && self.heard(task)
                && task.apply(Event::Wait, Timestamp::now()).is_ok()
        });
        if goes_on == Some(true) {
            let (crew, id) = (Arc::clone(self.crew), self.id.to_owned());
            self.crew.spawn(async move { crew.keep(&id).await });
        }
        self.crew.kick();
    }
}

impl Crew {
    pub(in crate::crew) fn not_closing(&self, id: &str) -> Result<(), ApiError> {
        if self.edit(id, |task| task.live.is_closing) == Some(true) {
            return Err(refused(&Refused(
                "the task is being merged or closed now; look at it again in a moment",
            )));
        }
        Ok(())
    }

    /// Holds a task whose state is one of `states`, its run ended.
    pub(in crate::crew) async fn claim<'a>(
        self: &'a Arc<Self>,
        id: &'a str,
        states: &[CrewTaskState],
    ) -> Result<Claim<'a>, ApiError> {
        self.must_be_open(id).await?;
        self.not_closing(id)?;
        let (known, wait) = self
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
                if state == CrewTaskState::Done && task.has_unread() {
                    return Err(Refused(
                        "there are messages it has not read; send it one more to have it go on with them",
                    ));
                }
                task.live.is_closing = true;
                // In the same step: what a closed task waits for starts it no more.
                let wait = task.live.hold.take().map(|hold| hold.watch);
                let unread = task.live.unread.iter();
                let known: Vec<String> = unread.map(|message| message.id.clone()).collect();
                Ok((known, wait))
            })
            .ok_or_else(|| task_not_found(id))?
            .map_err(|error| refused(&error))?;
        let claim = Claim {
            crew: self,
            id,
            known,
        };
        if let Some(watch) = wait {
            let why = Some("the task was closed");
            self.end_watch(&watch, CrewWatchState::Cancelled, why).await;
        }
        // Nothing writes in its worktree from here on.
        if !self.end_run(id).await {
            return Err(refused(&Refused(
                "its program has not ended yet; try again in a moment",
            )));
        }
        Ok(claim)
    }
}
