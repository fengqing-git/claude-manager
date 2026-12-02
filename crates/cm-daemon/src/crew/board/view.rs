//! A task as clients see it, with whose move it is.

use cm_proto::{
    CrewNext, CrewQuestionTo, CrewTask, CrewTaskState, CrewWait, CrewWaitReason, TeamInput,
};

use super::{Live, Task};

/// What a view needs besides the task.
#[derive(Debug, Clone, Copy)]
pub(in crate::crew) struct About {
    /// The card it was given to is still there.
    pub(in crate::crew) has_card: bool,
    pub(in crate::crew) is_live: bool,
    /// Its worker cannot work until the person does something (signs in, say).
    pub(in crate::crew) needs_person: bool,
    /// Something it waits for was discarded or stopped, or is gone.
    pub(in crate::crew) is_stuck: bool,
}

impl Task {
    pub(in crate::crew) fn view(&self, about: About) -> CrewTask {
        let Live {
            run,
            activity,
            wait,
            unread,
            ..
        } = &self.live;
        let is_waiting = self.state == CrewTaskState::Waiting;
        CrewTask {
            id: self.id.clone(),
            goal: self.goal.clone(),
            project: self.project.clone(),
            title: self.title.clone(),
            reference: self.reference.clone(),
            member: self.member.clone().filter(|_| about.has_card),
            member_name: self.member_name.clone(),
            worker: self.worker.clone(),
            worker_name: self.worker_name.clone(),
            state: self.state,
            next: self.next(about),
            activity: activity
                .clone()
                .filter(|_| self.state == CrewTaskState::Working),
            wait: wait.clone().filter(|_| is_waiting),
            question: self.question.clone(),
            stop: self.stop.clone(),
            outcome: self.outcome,
            summary: self.summary.clone(),
            closed: self.closed.clone(),
            depends_on: self.depends_on.clone(),
            uses: self.uses.clone(),
            workspace: self.workspace,
            branch: self.branch.clone(),
            worktree: self.worktree.clone(),
            changes: self.changes,
            chat: run.as_ref().and_then(|run| run.chat.clone()),
            host: run.as_ref().and_then(|run| run.host.clone()),
            session: self.session.clone(),
            has_transcript: self.has_transcript,
            input: TeamInput {
                is_live: about.is_live,
                can_continue: !self.is_read_only,
            },
            unread: u32::try_from(unread.len()).unwrap_or(u32::MAX),
            created_at: self.created_at,
            started_at: self.started_at,
            settled_at: self.settled_at,
            since: self.since,
        }
    }

    /// Whose move it is.
    pub(in crate::crew) fn next(&self, about: About) -> CrewNext {
        match self.state {
            CrewTaskState::Working => CrewNext::Member,
            CrewTaskState::Asking => match &self.question {
                Some(question) if question.to == CrewQuestionTo::You => CrewNext::You,
                _ => CrewNext::Lead,
            },
            CrewTaskState::Stopped | CrewTaskState::Done => CrewNext::Lead,
            CrewTaskState::Closed => CrewNext::Nobody,
            CrewTaskState::Waiting => waiting_next(self.live.wait.as_ref(), about),
        }
    }
}

fn waiting_next(wait: Option<&CrewWait>, about: About) -> CrewNext {
    if !about.has_card {
        return CrewNext::Lead;
    }
    match wait.map(|wait| wait.reason) {
        Some(CrewWaitReason::Dependency) if about.is_stuck => CrewNext::Lead,
        Some(CrewWaitReason::Resting) if about.needs_person => CrewNext::You,
        Some(CrewWaitReason::Folder) => CrewNext::You,
        _ => CrewNext::Itself,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewQuestion, CrewWait};
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::super::record::tests::task;
    use super::*;

    const FINE: About = About {
        has_card: true,
        is_live: true,
        needs_person: false,
        is_stuck: false,
    };

    fn waits(reason: CrewWaitReason) -> Option<CrewWait> {
        Some(CrewWait {
            reason,
            tasks: Vec::new(),
            capacity: None,
            until: None,
            short: None,
            wider: None,
        })
    }

    #[test]
    fn every_row_says_whose_move_it_is() {
        let next = |state, wait, to: Option<CrewQuestionTo>, about| {
            let mut task = task("taaaaa");
            task.state = state;
            task.live.wait = wait;
            task.question = to.map(|to| CrewQuestion {
                id: "q1".into(),
                text: "?".into(),
                options: Vec::new(),
                to,
                at: Timestamp::UNIX_EPOCH,
            });
            task.view(about).next
        };
        use CrewTaskState::{Asking, Closed, Done, Stopped, Waiting, Working};
        use CrewWaitReason::{Capacity, Dependency, Memory, Paused, Resting, Seat};
        assert_eq!(next(Working, None, None, FINE), CrewNext::Member);
        assert_eq!(
            next(Asking, None, Some(CrewQuestionTo::Lead), FINE),
            CrewNext::Lead
        );
        assert_eq!(
            next(Asking, None, Some(CrewQuestionTo::You), FINE),
            CrewNext::You
        );
        assert_eq!(next(Stopped, None, None, FINE), CrewNext::Lead);
        assert_eq!(next(Done, None, None, FINE), CrewNext::Lead);
        assert_eq!(next(Closed, None, None, FINE), CrewNext::Nobody);
        for reason in [Dependency, Seat, Resting, Memory, Capacity, Paused] {
            assert_eq!(
                next(Waiting, waits(reason), None, FINE),
                CrewNext::Itself,
                "{reason:?}"
            );
        }
        let stuck = About {
            is_stuck: true,
            ..FINE
        };
        assert_eq!(
            next(Waiting, waits(Dependency), None, stuck),
            CrewNext::Lead
        );
        let signed_out = About {
            needs_person: true,
            ..FINE
        };
        assert_eq!(
            next(Waiting, waits(Resting), None, signed_out),
            CrewNext::You
        );
        assert_eq!(
            next(Waiting, waits(CrewWaitReason::Folder), None, FINE),
            CrewNext::You
        );
        let no_card = About {
            has_card: false,
            ..FINE
        };
        assert_eq!(next(Waiting, waits(Seat), None, no_card), CrewNext::Lead);
        let mut task = task("taaaaa");
        task.live.wait = waits(Seat);
        assert_eq!(task.view(no_card).member, None);
    }
}
