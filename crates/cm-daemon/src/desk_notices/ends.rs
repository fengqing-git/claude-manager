//! How a goal's 駕駛員 left it: it answered the person, or nothing of the goal is open any more.

use std::collections::HashSet;

use cm_proto::{
    CrewGoal, CrewGoalState, CrewLandingState, CrewProject, DeskNoticeAnswer, DeskNoticeBody,
    DeskNoticeGroup, DeskNoticePlace, DeskNoticeSource,
};
use jiff::Timestamp;

use super::card::Card;
use super::crew::{lead, project_name};
use super::sight::About;
use super::text;

/// Goals that had something open, for telling when nothing is any more. How a goal stood as
/// the daemon started is no news.
#[derive(Debug, Default)]
pub(super) struct Goals {
    busy: HashSet<String>,
    /// Those the person was asked to land: that they are done was told with it.
    landing: HashSet<String>,
}

fn has_open(goal: &CrewGoal) -> bool {
    let counts = &goal.counts;
    counts.needs_you + counts.working + counts.waiting + counts.for_lead > 0
}

impl Goals {
    /// Whether the goal, as it is now, came to its end.
    pub(super) fn see(&mut self, goal: &CrewGoal) -> bool {
        if goal.is_archived {
            self.told(&goal.id);
            return false;
        }
        let counts = &goal.counts;
        if counts.working + counts.waiting + counts.for_lead > 0 {
            self.landing.remove(&goal.id);
        }
        if has_open(goal) {
            self.busy.insert(goal.id.clone());
            return false;
        }
        if !self.busy.contains(&goal.id) || !is_over(goal) {
            return false;
        }
        if self.landing.contains(&goal.id) {
            self.told(&goal.id);
            return false;
        }
        true
    }

    /// The person was asked for the yes it lands with.
    pub(super) fn asked_to_land(&mut self, goal: &str) {
        self.landing.insert(goal.to_owned());
    }

    /// The person knows: it takes something new to end again.
    pub(super) fn told(&mut self, goal: &str) {
        self.busy.remove(goal);
        self.landing.remove(goal);
    }
}

/// Nothing of the goal is open, and its 駕駛員 rests.
pub(super) fn is_over(goal: &CrewGoal) -> bool {
    let is_landing = goal
        .landing
        .as_ref()
        .is_some_and(|landing| landing.state == CrewLandingState::Landing);
    !goal.is_archived
        && !has_open(goal)
        && goal.counts.closed > 0
        && goal.state == CrewGoalState::Idle
        && !is_landing
}

fn source_of(project: &CrewProject, goal: &CrewGoal) -> DeskNoticeSource {
    DeskNoticeSource {
        member: lead(project, goal),
        project: Some(project_name(project)).filter(|name| !name.is_empty()),
        goal: text::title_of(Some(&goal.title)),
        ..DeskNoticeSource::default()
    }
}

fn card(project: &CrewProject, goal: &CrewGoal, body: DeskNoticeBody, at: Timestamp) -> Card {
    let word = match body {
        DeskNoticeBody::GoalFinished { .. } => "goal",
        _ => "reply",
    };
    let about = About {
        session: goal.session.clone(),
        project: Some(project.id.clone()),
        goal: Some(goal.id.clone()),
        ..About::default()
    };
    Card::passing(
        format!("{word}:{}:{}", goal.id, at.as_millisecond()),
        DeskNoticeGroup::Finished,
        at,
        body,
        DeskNoticePlace::Goal {
            project: project.id.clone(),
            goal: goal.id.clone(),
            task: None,
        },
    )
    .of(source_of(project, goal), about)
    .answered_by(DeskNoticeAnswer::CrewGoal {
        goal: goal.id.clone(),
    })
}

/// The goal came to its end; `said`: the end of what its 駕駛員 said last.
pub(super) fn finished(
    project: &CrewProject,
    goal: &CrewGoal,
    said: Option<&str>,
    at: Timestamp,
) -> Card {
    let body = DeskNoticeBody::GoalFinished {
        tasks: goal.counts.closed,
        text: text::prose_of(said),
    };
    card(project, goal, body, at)
}

/// Its 駕駛員 answered the person.
pub(super) fn replied(
    project: &CrewProject,
    goal: &CrewGoal,
    said: Option<&str>,
    at: Timestamp,
) -> Card {
    let body = DeskNoticeBody::LeadReplied {
        text: text::prose_of(said),
    };
    card(project, goal, body, at)
}

#[cfg(test)]
#[path = "ends_tests.rs"]
mod tests;
