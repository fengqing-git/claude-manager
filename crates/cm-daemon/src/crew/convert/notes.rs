//! What each goal's 駕駛員 is told of the conversion.

use cm_store::{CrewConversion, CrewNewsRecord};
use jiff::Timestamp;

use crate::crew::news::News;

/// Most tasks listed; `tasks` has the rest.
const MAX_NOTED: usize = 100;
const MAX_NOTED_CHARS: usize = 300;

/// Each goal's 駕駛員 is told once, in its instructions as it next takes the goal up.
pub(super) fn add(conversion: &mut CrewConversion, now: Timestamp) {
    let mut notes: Vec<CrewNewsRecord> = Vec::new();
    for goal in conversion.goals.iter().filter(|goal| !goal.is_archived) {
        let stopped: Vec<String> = conversion
            .tasks
            .iter()
            .filter(|task| task.task.goal == goal.id && task.task.stop.is_some())
            .map(|task| {
                let before = task
                    .history
                    .last()
                    .and_then(|event| event.text.clone())
                    .unwrap_or_default();
                crate::team::stream::clean(
                    &format!(
                        "- {} “{}” ({}): {before}",
                        task.task.id, task.task.title, task.task.member_name
                    ),
                    MAX_NOTED_CHARS,
                )
            })
            .collect();
        let mut text = String::from(
            "[Claude Manager] 協作 was rewritten with this update. You have new tools (server crew): \
             members, start, tasks, read, send, answer, stop, move, merge, close, update, land, \
             propose_lineup, apply_lineup, notes. You name the member of every task, nothing is \
             reassigned, reviewed or merged by itself, and you merge tasks into the goal's branch \
             and land it. The team's memory is the project's handbook now (notes).",
        );
        if stopped.is_empty() {
            text.push_str(" No task of this goal was under way.");
        } else {
            text.push_str(
                "\nThese tasks were not finished and are stopped; their branches and conversations \
                 are kept. Leave them, and the goal's branch, as they are until the user asks: \
                 then send a task a message to go on, merge what it has, move it, or close it.",
            );
        }
        let more = stopped.len().saturating_sub(MAX_NOTED);
        let mut tasks = stopped;
        tasks.truncate(MAX_NOTED);
        notes.push(News::Converted { text, tasks, more }.record(&goal.id, false));
    }
    for note in &mut notes {
        note.at = now;
    }
    conversion.news = notes;
}
