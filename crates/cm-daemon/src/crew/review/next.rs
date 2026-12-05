//! What the lead does next with a done task, as the facts have it.

use cm_proto::{CrewOutcome, CrewStanding, CrewTaskState, CrewVerdict, MAX_CREW_REVIEW_ROUNDS};

use crate::crew::Crew;
use crate::crew::board::Task;

impl Crew {
    /// `verdict`: of its latest report, which a review may not hold yet.
    pub(in crate::crew) fn done_next(&self, id: &str, verdict: Option<CrewVerdict>) -> String {
        let has_hand_in = self.hands_in(id);
        let state = self.state();
        let Some(task) = state.tasks.get(id) else {
            return "Next: read it.".to_owned();
        };
        if let Some(review) = &task.review {
            return of_review(id, &review.of, verdict.or(review.verdict));
        }
        if let Some(next) = of_standing(task) {
            return next.to_owned();
        }
        let reviewers: Vec<&Task> = state
            .tasks
            .values()
            .filter(|other| {
                other.goal == task.goal
                    && other.state != CrewTaskState::Closed
                    && other.review.as_ref().is_some_and(|review| review.of == id)
            })
            .collect();
        let awaiting = reviewers.iter().find_map(|reviewer| {
            let review = reviewer.review.as_ref()?;
            review.is_sent_back.then_some((&reviewer.id, review.round))
        });
        if let Some((reviewer, round)) = awaiting {
            return if round < MAX_CREW_REVIEW_ROUNDS {
                format!("Next: its fix goes back to reviewer {reviewer} by itself: wait for that.")
            } else {
                format!(
                    "Next: review {reviewer} has had all its rounds: read the fix yourself, then \
                     merge it or send it more."
                )
            };
        }
        let under_way = reviewers.iter().find(|reviewer| {
            matches!(
                reviewer.state,
                CrewTaskState::Waiting | CrewTaskState::Working | CrewTaskState::Asking
            )
        });
        if let Some(reviewer) = under_way {
            return format!(
                "Next: reviewer {} has not reported yet: wait for it before you merge.",
                reviewer.id
            );
        }
        let next = crate::crew::handin::next_step(task, has_hand_in);
        if task.standing == Some(CrewStanding::Unverified) {
            return next.replacen(
                "Next: ",
                "Next: it is not verified, so check it first; then ",
                1,
            );
        }
        next
    }
}

fn of_review(review: &str, of: &str, verdict: Option<CrewVerdict>) -> String {
    match verdict {
        Some(CrewVerdict::FixThenMerge) => format!(
            "Next: send its comments to the author with send from_review {review} (and text). \
             Keep this review open: the fix comes back to it."
        ),
        Some(CrewVerdict::Ready) => {
            format!("Next: merge {of}, then close this review as accepted.")
        }
        None => format!(
            "Next: read it; send its comments back with send from_review {review}, or merge {of} \
             and close this review as accepted."
        ),
    }
}

/// A report that says it is not done says what comes next by itself.
fn of_standing(task: &Task) -> Option<&'static str> {
    match task.standing {
        Some(CrewStanding::WaitingExternal) => Some(
            "Next: it waits for something outside it: watch for that, and send it what happened.",
        ),
        Some(CrewStanding::NeedsDecision) => {
            Some("Next: decide it (ask_user when it is the person's to decide), then send it that.")
        }
        Some(CrewStanding::Failed) => {
            Some("Next: read why, then send it more, move it, or close it.")
        }
        None if task.outcome == Some(CrewOutcome::Failed) => {
            Some("Next: read why, then send it more, move it, or close it.")
        }
        _ => None,
    }
}
