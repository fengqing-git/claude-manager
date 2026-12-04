//! What a notification of 協作 is about, read from the crew as it stands when it goes: its title,
//! its ids, what it waits for and the words that go with it.

use cm_chat_proto::ChatRef;
use cm_proto::{CrewGoal, CrewNext, CrewTask, CrewTaskState, CrewWaitReason, TeamMemberRef};
use cm_remote::api::CrewGoalNeed;
use cm_remote::{PushCrewNeed, PushTrigger};

use super::crew::Subject;
use crate::remote::crew::view::{View, account, need_of};

/// What a notification says, before the phone has its say.
pub(crate) struct Said {
    pub(crate) title: String,
    pub(crate) account: [u8; 16],
    project: String,
    goal: String,
    task: String,
    member: String,
    need: PushCrewNeed,
    words: Option<String>,
}

/// Every open task that needs the person, and every goal not archived.
pub(crate) fn standing(view: &View) -> (Vec<CrewTask>, Vec<CrewGoal>) {
    let goals = view
        .crew
        .projects()
        .iter()
        .flat_map(|project| view.crew.goals(&project.id).unwrap_or_default())
        .filter(|goal| !goal.is_archived)
        .collect();
    (view.crew.needing_person(), goals)
}

pub(crate) fn is_member(view: &View, worker: &TeamMemberRef) -> bool {
    view.crew.projects().iter().any(|project| {
        project
            .members
            .iter()
            .any(|member| member.worker == *worker)
    })
}

/// The conversation that shows what `subject` is about, while it runs.
pub(crate) fn chat_of(view: &View, subject: &Subject) -> Option<ChatRef> {
    match subject {
        Subject::Task(id) => view.crew.open_view(id)?.chat,
        Subject::Goal(id) | Subject::Reply(id) => view.crew.goal_view(id).ok()?.chat,
        Subject::Worker(_) => None,
    }
}

fn account_bytes(worker: &TeamMemberRef) -> [u8; 16] {
    match worker {
        TeamMemberRef::Account(id) => account(*id).as_uuid().into_bytes(),
        TeamMemberRef::Agent(_) => [0; 16],
    }
}

/// What a notification about `subject` says now; `None` once there is nothing to say.
pub(crate) fn said_of(view: &View, subject: &Subject, line: Option<&str>) -> Option<Said> {
    match subject {
        Subject::Task(id) => {
            let task = view.crew.open_view(id)?;
            let need = task_need(&task)?;
            let shown = view.task(&task);
            Some(Said {
                title: shown.title,
                account: account_bytes(&task.worker),
                project: task.project,
                goal: task.goal,
                task: task.id,
                member: task.member_name,
                need,
                words: shown
                    .question
                    .filter(|_| need == PushCrewNeed::Question)
                    .map(|question| question.text.text),
            })
        }
        Subject::Goal(id) | Subject::Reply(id) => {
            let goal = view.crew.goal_view(id).ok()?;
            let is_reply = matches!(subject, Subject::Reply(_));
            let need = match need_of(&goal) {
                Some(need) => goal_need(need),
                None if is_reply => PushCrewNeed::NoLead,
                None => return None,
            };
            if is_reply && goal.is_archived {
                return None;
            }
            let lead = goal.lead.as_ref().map(|lead| account_bytes(&lead.worker));
            let places = view.places_of_goal(&goal.project, &goal.folder);
            Some(Said {
                title: view.goal(&goal).title,
                account: lead.unwrap_or_default(),
                project: goal.project,
                goal: goal.id,
                task: String::new(),
                member: String::new(),
                need,
                words: line.map(|line| places.words(line)),
            })
        }
        Subject::Worker(worker) => {
            let name = view.crew.name_of(worker)?;
            let problem = view.crew.problem_of(worker)?;
            Some(Said {
                title: name,
                account: account_bytes(worker),
                project: String::new(),
                goal: String::new(),
                task: String::new(),
                member: String::new(),
                need: worker_need(problem),
                words: None,
            })
        }
    }
}

pub(crate) fn trigger_of<'a>(subject: &Subject, said: &'a Said) -> PushTrigger<'a> {
    match subject {
        Subject::Task(_) => PushTrigger::CrewTask {
            project: &said.project,
            goal: &said.goal,
            task: &said.task,
            member: &said.member,
            need: said.need,
            question: said.words.as_deref(),
        },
        Subject::Goal(_) => PushTrigger::CrewGoal {
            project: &said.project,
            goal: &said.goal,
            need: said.need,
        },
        Subject::Reply(_) => PushTrigger::CrewReply {
            project: &said.project,
            goal: &said.goal,
            summary: said.words.as_deref(),
        },
        Subject::Worker(_) => PushTrigger::CrewWorker { need: said.need },
    }
}

fn task_need(task: &CrewTask) -> Option<PushCrewNeed> {
    if task.next != CrewNext::You {
        return None;
    }
    let reason = task.wait.as_ref().map(|wait| wait.reason);
    Some(match (task.state, reason) {
        (CrewTaskState::Asking, _) => PushCrewNeed::Question,
        (_, Some(CrewWaitReason::Folder)) => PushCrewNeed::TaskFolder,
        _ => PushCrewNeed::Worker,
    })
}

fn goal_need(need: CrewGoalNeed) -> PushCrewNeed {
    match need {
        CrewGoalNeed::AskFirst => PushCrewNeed::AskFirst,
        CrewGoalNeed::Menu => PushCrewNeed::Menu,
        CrewGoalNeed::Authorize => PushCrewNeed::Authorize,
        CrewGoalNeed::Folder => PushCrewNeed::GoalFolder,
        CrewGoalNeed::Landing => PushCrewNeed::Landing,
        CrewGoalNeed::NoLead | CrewGoalNeed::Unknown => PushCrewNeed::NoLead,
    }
}

fn worker_need(problem: cm_proto::CrewProblem) -> PushCrewNeed {
    use cm_proto::CrewProblem as Problem;
    match problem {
        Problem::SignedOut => PushCrewNeed::SignedOut,
        Problem::ProgramMissing => PushCrewNeed::ProgramMissing,
        Problem::VersionNotAllowed => PushCrewNeed::VersionNotAllowed,
        Problem::NeedsAuthorization => PushCrewNeed::NeedsAuthorization,
        Problem::CannotStart => PushCrewNeed::CannotStart,
    }
}
