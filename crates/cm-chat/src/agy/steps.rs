//! The model's list of what it has to do (`update_steps`), for the desktop's panel. Each call has
//! the whole of it; one that failed, as with a word it does not know, changed nothing.

use cm_chat_proto::desktop::{DesktopPlanItem, DesktopPlanStatus};
use cm_chat_proto::limits::one_line;
use serde_json::Value;

use super::call::{Call, Stage};
use super::wire::{list, text};

/// The tool that makes it: the list is all that is shown of it.
pub(crate) const TOOL: &str = "update_steps";
/// The tool itself takes twelve.
const MAX_STEPS: usize = 100;

/// The whole list, as `call` leaves it; none for a call that is not about it.
pub(crate) fn list_of(call: &Call) -> Option<Vec<DesktopPlanItem>> {
    if call.name != TOOL || call.stage != Stage::Completed || !call.args.is_object() {
        return None;
    }
    let step = |step: &Value| {
        Some(DesktopPlanItem {
            content: one_line(text(step, "title")?),
            status: match text(step, "status").unwrap_or_default() {
                "in_progress" => DesktopPlanStatus::InProgress,
                "done" => DesktopPlanStatus::Completed,
                "skipped" => DesktopPlanStatus::Skipped,
                "failed" => DesktopPlanStatus::Failed,
                _ => DesktopPlanStatus::Pending,
            },
        })
    };
    let steps = list(&call.args, "steps").iter();
    Some(steps.filter_map(step).take(MAX_STEPS).collect())
}

#[cfg(test)]
mod tests {
    use DesktopPlanStatus::{Completed, Failed, InProgress, Pending, Skipped};
    use cm_chat_proto::Timestamp;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn call(name: &str, status: &str, args: &Value) -> Call {
        let told =
            json!({ "toolCallId": "call-1", "name": name, "status": status, "rawInput": args });
        Call::new(&told, Timestamp::UNIX_EPOCH).expect("a call")
    }

    #[test]
    fn a_list_that_was_taken_is_the_whole_of_it() {
        let words = ["pending", "in_progress", "done", "skipped", "failed", "new"];
        let steps: Value = words
            .iter()
            .map(|status| json!({ "title": format!("{status} it\nat once"), "status": status }))
            .collect();
        let args = json!({ "steps": steps });
        let read = list_of(&call(TOOL, "completed", &args)).expect("a list");
        let statuses: Vec<DesktopPlanStatus> = read.iter().map(|step| step.status).collect();
        assert_eq!(
            statuses,
            [Pending, InProgress, Completed, Skipped, Failed, Pending]
        );
        assert_eq!(read[1].content, "in_progress it");
        let empty = json!({ "steps": [] });
        assert_eq!(list_of(&call(TOOL, "completed", &empty)), Some(Vec::new()));
        for other in [
            call(TOOL, "in_progress", &args),
            call(TOOL, "failed", &args),
            call(TOOL, "completed", &Value::Null),
            call("run_command", "completed", &args),
        ] {
            assert_eq!(list_of(&other), None);
        }
    }
}
