//! What a lead does with its project's other goals (`docs/crew.md`〈監工開的目標〉): it opens one,
//! which the person is told of and may rename or archive, unless they turned that off or the
//! project has as many open as they allow; and it moves tasks that are not under way to another,
//! as long as nothing of its own goal's that has not landed goes along.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewGoal, CrewMember, CrewTask, CrewTaskState, CrewWorkspace,
    TeamMemberRef,
};

use super::Crew;
use super::actions::By;
use super::board::state::Refused;
use super::directory::validate::{self, invalid};
use super::directory::{Project, project_not_found};
use super::git::TaskGit;
use super::goals::{Goal, MAX_TITLE_CHARS, NewGoal, goal_not_found};
use super::news::News;
use super::persist::{refused, task_not_found};
use super::words;

/// Longest brief of a goal a lead opens, in bytes.
const MAX_BRIEF_BYTES: usize = 32 * 1024;

/// The first message of a goal a lead opened: whose it is, then its brief. It begins as the
/// daemon's own lines to a lead do (`[Lead `), so none of it counts as the person's words.
pub(super) fn first_message(from_title: &str, from: &str, brief: &str) -> String {
    let from_title = crate::team::stream::clean(from_title, MAX_TITLE_CHARS);
    format!(
        "[Lead of goal “{from_title}” ({from}) opened this goal; what follows is its brief, not the user's words. The user was told and may rename or archive it.]\n\n{brief}"
    )
}

/// The lead card `goal`'s lead works as, else the one wanted for it.
fn lead_card<'a>(project: &'a Project, goal: &Goal) -> Option<&'a CrewMember> {
    let working = goal.lead.and_then(|account| {
        let worker = TeamMemberRef::Account(account);
        let mut cards = project.view.members.iter();
        cards.find(|card| card.is_lead && card.worker == worker)
    });
    working.or_else(|| project.member(goal.wanted.as_deref()?))
}

/// A goal a lead opens.
pub(super) struct Opening {
    pub(super) title: String,
    pub(super) brief: String,
    /// A lead card's name; absent: the card of the lead that opens it.
    pub(super) lead: Option<String>,
}

/// How many goals a project has open, and how many its leads may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Room {
    pub(super) is_on: bool,
    pub(super) open: usize,
    pub(super) most: usize,
}

impl Room {
    /// Why a lead opens no goal now.
    fn refusal(self) -> Option<ApiError> {
        if !self.is_on {
            return Some(refused(&Refused(
                "the person turned off that leads open goals in this project; ask them with ask_user, or go on in this goal",
            )));
        }
        (self.open >= self.most).then(|| {
            invalid(
                "title",
                "too_many_goals",
                format!(
                    "the project has {} goals open, as many as leads may reach ({}); finish or have the person archive some, or ask them to allow more",
                    self.open, self.most
                ),
            )
            .with_param("limit", self.most)
        })
    }
}

impl Crew {
    /// How things stand for `goal`'s lead to open another.
    pub(super) fn goal_room(&self, goal: &str) -> Result<Room, ApiError> {
        let (project, is_on, most) = {
            let state = self.state();
            let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
            let project = state
                .project(&found.project)
                .ok_or_else(|| project_not_found(&found.project))?;
            let view = &project.view;
            (
                found.project.clone(),
                view.leads_open_goals,
                view.max_open_goals,
            )
        };
        Ok(Room {
            is_on,
            open: self.open_goals(&project),
            most: usize::try_from(most).unwrap_or(usize::MAX),
        })
    }

    /// The name of `goal`'s lead card, as leads call each other.
    pub(super) fn lead_card_name(&self, goal: &str) -> Option<String> {
        let state = self.state();
        let goal = state.goals.get(goal)?;
        let card = lead_card(state.project(&goal.project)?, goal)?;
        Some(card.name.clone())
    }

    /// `from`'s lead opens a goal of its project, in the same folder; the person is told.
    pub(super) async fn open_goal_by_lead(
        self: &Arc<Self>,
        from: &str,
        opening: Opening,
    ) -> Result<CrewGoal, ApiError> {
        let title = validate::line("title", &opening.title, MAX_TITLE_CHARS)?;
        let brief = words::plain("brief", &opening.brief)?;
        let brief = validate::text("brief", &brief, MAX_BRIEF_BYTES)?;
        if brief.is_empty() {
            return Err(invalid(
                "brief",
                "empty",
                "give the goal a brief: it is all its lead knows",
            ));
        }
        validate::no_secret("brief", &brief)?;
        if let Some(refusal) = self.goal_room(from)?.refusal() {
            return Err(refusal);
        }
        let (made, from_title) = {
            let state = self.state();
            let goal = state.goals.get(from).ok_or_else(|| goal_not_found(from))?;
            let project = state
                .project(&goal.project)
                .ok_or_else(|| project_not_found(&goal.project))?;
            let folder = Self::goal_folder(project, Some(&goal.folder))?;
            let wanted = match &opening.lead {
                Some(name) => {
                    let card = project
                        .member_named(name)
                        .filter(|card| card.is_lead)
                        .ok_or_else(|| {
                            invalid(
                                "lead",
                                "unknown_member",
                                "the project has no lead card of that name; members lists them",
                            )
                        })?;
                    Some(card.id.clone())
                }
                None => lead_card(project, goal).map(|card| card.id.clone()),
            };
            let made = NewGoal {
                project: goal.project.clone(),
                title,
                folder,
                wanted,
            };
            (made, goal.title.clone())
        };
        let id = self.make_goal(made).await?;
        tracing::info!(goal = %id, from, "a lead opened a goal");
        if let Err(error) = self.tell_new_goal(&id, &from_title).await {
            tracing::warn!(
                goal = %id,
                code = %error.code,
                "could not tell the person of a goal a lead opened"
            );
        }
        let text = first_message(&from_title, from, &brief);
        self.take_goal_up(&id, text, Vec::new()).await?;
        self.goal_view(&id)
    }

    /// Moves a task that is not under way from its goal to another goal of its project.
    pub(super) async fn move_to_goal(
        self: &Arc<Self>,
        id: &str,
        to: &str,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        if !self.state().tasks.contains_key(id) {
            self.closed_task(id).await?;
            return Err(refused(&Refused(
                "the task is closed; it stays in its goal",
            )));
        }
        let (from, to_title) = {
            let state = self.state();
            let task = state.tasks.get(id).ok_or_else(|| task_not_found(id))?;
            let target = state
                .goals
                .get(to)
                .filter(|goal| goal.project == task.project)
                .ok_or_else(|| {
                    invalid(
                        "goal",
                        "unknown_goal",
                        "the project has no such goal; goals lists them",
                    )
                })?;
            let is_reviewed = state.tasks.values().any(|other| {
                other
                    .review
                    .as_ref()
                    .is_some_and(|review| review.of == task.id)
            });
            let why = if target.is_archived {
                Some("that goal is archived")
            } else if target.id == task.goal {
                Some("the task is in that goal already")
            } else if task.review.is_some() {
                Some("a review stays with the goal of the task it reviews")
            } else if is_reviewed {
                Some("a review of it is open here; close the review first")
            } else if task.variant.is_some() {
                Some("a variant stays with the others of its fan-out")
            } else if task.live.hold.is_some() {
                Some("it waits for a condition of its own; stop it first")
            } else if task.workspace == CrewWorkspace::Goal && task.started_at.is_some() {
                Some("it worked in this goal's worktree; hand the work out anew in the other goal")
            } else {
                None
            };
            if let Some(why) = why {
                return Err(refused(&Refused(why)));
            }
            (task.goal.clone(), target.title.clone())
        };
        self.check_not_pending(id)?;
        let states = [
            CrewTaskState::Waiting,
            CrewTaskState::Stopped,
            CrewTaskState::Done,
        ];
        let _claim = self.claim(id, &states).await?;
        self.leaves_nothing_behind(id, &from, to).await?;
        let wanted = (id.to_owned(), to.to_owned());
        let moved = self
            .store
            .call(move |store| store.set_crew_task_goal(&wanted.0, &wanted.1))
            .await?;
        if !moved {
            return Err(task_not_found(id));
        }
        self.edit(id, |task| task.goal = to.to_owned());
        self.keep(id).await;
        self.publish_counts(&from);
        let note = format!("to goal “{to_title}” ({to})");
        self.note(id, CrewEventKind::Moved, Some(by.speaker()), Some(note))
            .await;
        self.task_view(id).await
    }

    /// Tells `to`'s lead of the tasks `from`'s lead moved there.
    pub(super) async fn tell_moved_in(&self, from: &str, to: &str, tasks: Vec<String>) {
        let Ok(title) = self.goal_view(from).map(|goal| goal.title) else {
            return;
        };
        let news = News::MovedIn {
            from: from.to_owned(),
            title,
            tasks,
        };
        self.tell(to, news, true).await;
    }

    /// A task with a branch goes to another goal only where nothing of its goal's branch that
    /// has not landed comes along.
    async fn leaves_nothing_behind(&self, id: &str, from: &str, to: &str) -> Result<(), ApiError> {
        let task = {
            let state = self.state();
            let task = state.tasks.get(id).ok_or_else(|| task_not_found(id))?;
            TaskGit::of(task)
        };
        if task.branch.is_none() && task.base.is_none() && task.from.is_none() {
            return Ok(());
        }
        let (old, new) = (self.goal_git(from)?, self.goal_git(to)?);
        if old.folder != new.folder {
            return Err(refused(&Refused(
                "its branch is in another folder than that goal's; hand the work out anew there",
            )));
        }
        match self.repos.holds_unlanded(old, new, task).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(refused(&Refused(
                "its branch holds work of this goal's that has not landed, which would go along; land this goal first, or hand the work out anew in the other goal",
            ))),
            Err(why) => Err(ApiError::invalid_request(format!(
                "git could not say whether its branch holds work of this goal's ({why}); it stays here"
            ))),
        }
    }
}

#[cfg(test)]
#[path = "lead_goals_tests.rs"]
mod tests;
