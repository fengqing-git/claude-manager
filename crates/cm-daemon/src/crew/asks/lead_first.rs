//! A command a member put to 駕駛員 is 駕駛員's first (`docs/crew.md`〈指令核准〉): the person decides
//! it too once 駕駛員 passes it on with its advice, or once nobody decided it in time.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewAdvice, CrewPassedOn, CrewQuestionKind, CrewQuestionTo, CrewTaskState};
use jiff::Timestamp;

use crate::crew::Crew;
use crate::crew::board::Task;

/// How long 駕駛員 has a command to itself.
pub(in crate::crew) const LEAD_FIRST: Duration = Duration::from_secs(10 * 60);

/// The command a task asks 駕駛員 to approve, which the person does not decide yet.
fn waits_for_lead(task: &Task) -> Option<(String, Timestamp)> {
    let question = task.question.as_ref()?;
    let waits = task.state == CrewTaskState::Asking
        && question.kind == Some(CrewQuestionKind::Command)
        && question.to == CrewQuestionTo::Lead
        && question.passed_on.is_none();
    waits.then(|| (question.id.clone(), question.at))
}

impl Crew {
    /// The task asked to run a command: the person decides it too after [`LEAD_FIRST`], or at
    /// once in a project without a lead.
    pub(in crate::crew) async fn lead_first(self: &Arc<Self>, id: &str) {
        let waiting = self
            .edit(id, |task| {
                waits_for_lead(task).map(|(question, _)| (question, task.project.clone()))
            })
            .flatten();
        let Some((question, project)) = waiting else {
            return;
        };
        if self.has_lead(&project) {
            self.pass_on_after(id, &question, LEAD_FIRST);
        } else {
            self.pass_on(id, &question, None).await;
        }
    }

    /// After a restart: what waited for 駕駛員 waits for the rest of its time.
    pub(in crate::crew) async fn restore_lead_first(self: &Arc<Self>) {
        let waiting: Vec<(String, String, Timestamp, String)> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter_map(|task| {
                    let (question, at) = waits_for_lead(task)?;
                    Some((task.id.clone(), question, at, task.project.clone()))
                })
                .collect()
        };
        let now = Timestamp::now();
        for (id, question, at, project) in waiting {
            let waited = Duration::try_from(now.duration_since(at)).unwrap_or_default();
            let left = LEAD_FIRST.saturating_sub(waited);
            if left.is_zero() || !self.has_lead(&project) {
                self.pass_on(&id, &question, None).await;
            } else {
                self.pass_on_after(&id, &question, left);
            }
        }
    }

    /// The person decides the command too: with 駕駛員's advice, which replaces any before, or
    /// without, as nobody decided it in time. Whether the question was open for it.
    pub(in crate::crew) async fn pass_on(
        self: &Arc<Self>,
        id: &str,
        question: &str,
        advice: Option<CrewAdvice>,
    ) -> bool {
        let now = Timestamp::now();
        let is_passed =
            self.edit(id, |task| {
                if task.state != CrewTaskState::Asking {
                    return false;
                }
                let Some(open) = task.question.as_mut().filter(|open| {
                    open.id == question && open.kind == Some(CrewQuestionKind::Command)
                }) else {
                    return false;
                };
                if advice.is_none() && open.passed_on.is_some() {
                    return false;
                }
                let at = open.passed_on.as_ref().map_or(now, |passed| passed.at);
                open.passed_on = Some(CrewPassedOn { advice, at });
                true
            }) == Some(true);
        if is_passed {
            self.keep(id).await;
        }
        is_passed
    }

    fn pass_on_after(self: &Arc<Self>, id: &str, question: &str, wait: Duration) {
        // A timer keeps nothing of the crew alive, and ends with it.
        let crew = Arc::downgrade(self);
        let closing = self.closing.clone();
        let (id, question) = (id.to_owned(), question.to_owned());
        self.spawn(async move {
            tokio::select! {
                () = closing.cancelled() => return,
                () = tokio::time::sleep(wait) => {}
            }
            if let Some(crew) = crew.upgrade() {
                crew.pass_on(&id, &question, None).await;
            }
        });
    }

    fn has_lead(&self, project: &str) -> bool {
        self.state()
            .project(project)
            .is_some_and(|project| project.view.members.iter().any(|member| member.is_lead))
    }
}
