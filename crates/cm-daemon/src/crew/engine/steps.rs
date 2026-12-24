//! What a run does now, from the transcript items its program gives: the calls under way, and
//! the activity to show. Calls are counted too, for a pause that waits until none runs.

use std::collections::{HashMap, HashSet};

use cm_proto::{CrewActivityKind, TeamJobItem};

use crate::crew::ASK_CALL;
use crate::team::stream::{self, Said};

/// Most calls under way that are followed.
const MAX_OPEN: usize = 256;

#[derive(Debug, Default)]
pub(super) struct Steps {
    open: HashMap<String, Activity>,
    /// Open calls in the order they began.
    order: Vec<String>,
    /// Open calls the model went on without.
    left: HashSet<String>,
    said: Option<Activity>,
}

pub(super) type Activity = (CrewActivityKind, Option<String>);

impl Steps {
    /// Whether a call has begun and not ended, other than those the model went on without.
    pub(super) fn is_mid_step(&self) -> bool {
        self.open.len() > self.left.len()
    }

    /// Takes `item`; the activity, when it is another one now.
    pub(super) fn see(&mut self, item: &TeamJobItem) -> Option<Activity> {
        match item {
            TeamJobItem::Tool {
                id, name, input, ..
            } => {
                self.began(id, call(name, input));
            }
            TeamJobItem::ToolResult { id, .. } => self.ended(id),
            TeamJobItem::Text { .. } | TeamJobItem::Thinking { .. } => {}
            _ => return None,
        }
        self.now()
    }

    pub(super) fn began(&mut self, id: &str, activity: Activity) {
        if self.open.len() >= MAX_OPEN && !self.open.contains_key(id) {
            return;
        }
        if self.open.insert(id.to_owned(), activity).is_none() {
            self.order.push(id.to_owned());
        }
    }

    pub(super) fn ended(&mut self, id: &str) {
        self.open.remove(id);
        self.order.retain(|open| open != id);
        self.left.remove(id);
    }

    /// The model went on without the call `id`, such as a development server: nothing waits for
    /// its end.
    pub(super) fn leave(&mut self, id: &str) {
        if self.open.contains_key(id) {
            self.left.insert(id.to_owned());
        }
    }

    /// The model waits for the call `id` again.
    pub(super) fn take_up(&mut self, id: &str) {
        self.left.remove(id);
    }

    /// The turn is over: whatever was under way is not any more.
    pub(super) fn clear(&mut self) {
        self.open.clear();
        self.order.clear();
        self.left.clear();
        self.said = None;
    }

    /// The activity, when it is another one than was last said.
    pub(super) fn now(&mut self) -> Option<Activity> {
        let now = self
            .order
            .iter()
            .rfind(|id| !self.left.contains(*id))
            .and_then(|id| self.open.get(id))
            .cloned()
            .unwrap_or((CrewActivityKind::Thinking, None));
        if self.said.as_ref() == Some(&now) {
            return None;
        }
        self.said = Some(now.clone());
        Some(now)
    }

    /// The model writes again, whatever was said last.
    pub(super) fn turn_began(&mut self) -> Option<Activity> {
        self.said = None;
        self.now()
    }
}

/// A call by its tool's name, as Claude Code names it, and its input.
pub(super) fn call(name: &str, input: &serde_json::Value) -> Activity {
    // What it asks to have approved is read where that is decided, not off a task's row.
    if name == ASK_CALL {
        return (CrewActivityKind::Tool, Some(name.to_owned()));
    }
    if name == "Bash"
        && let Some(command) = input.get("command").and_then(serde_json::Value::as_str)
    {
        return (
            CrewActivityKind::Command,
            Some(stream::first_line(command)).filter(|command| !command.is_empty()),
        );
    }
    let Said::ToolUse { step, .. } = stream::tool_use(name, input) else {
        return (CrewActivityKind::Tool, None);
    };
    (CrewActivityKind::Tool, Some(step))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(id: &str, name: &str, input: serde_json::Value) -> TeamJobItem {
        TeamJobItem::Tool {
            id: id.into(),
            name: name.into(),
            input,
            parent: None,
        }
    }

    fn result(id: &str) -> TeamJobItem {
        TeamJobItem::ToolResult {
            id: id.into(),
            output: String::new(),
            is_error: false,
            images: 0,
        }
    }

    #[test]
    fn says_the_latest_call_then_that_it_thinks_again() {
        let mut steps = Steps::default();
        assert_eq!(steps.turn_began(), Some((CrewActivityKind::Thinking, None)));
        assert_eq!(
            steps.see(&tool("a", "Bash", json!({"command": "cargo test\nls"}))),
            Some((CrewActivityKind::Command, Some("cargo test".into())))
        );
        assert_eq!(
            steps.see(&tool("b", "Edit", json!({"file_path": "/r/src/a.rs"}))),
            Some((CrewActivityKind::Tool, Some("Edit /r/src/a.rs".into())))
        );
        assert!(steps.is_mid_step());
        assert_eq!(
            steps.see(&result("b")),
            Some((CrewActivityKind::Command, Some("cargo test".into())))
        );
        assert_eq!(
            steps.see(&result("a")),
            Some((CrewActivityKind::Thinking, None))
        );
        assert!(!steps.is_mid_step());
        let text = TeamJobItem::Text {
            text: "ok".into(),
            group: None,
            parent: None,
        };
        assert_eq!(steps.see(&text), None, "nothing new");
        steps.began("c", (CrewActivityKind::Tool, None));
        steps.clear();
        assert!(!steps.is_mid_step());
        let asked = json!({"question": "May I?", "command": "git push"});
        assert_eq!(
            call(ASK_CALL, &asked),
            (CrewActivityKind::Tool, Some("mcp__task__ask".into()))
        );
    }

    #[test]
    fn a_call_the_model_went_on_without_is_no_step_until_it_waits_for_it_again() {
        let command = |text: &str| (CrewActivityKind::Command, Some(text.to_owned()));
        let mut steps = Steps::default();
        steps.see(&tool("a", "Bash", json!({"command": "npm run dev"})));
        steps.leave("a");
        assert!(!steps.is_mid_step());
        assert_eq!(steps.now(), Some((CrewActivityKind::Thinking, None)));
        assert_eq!(
            steps.see(&tool("b", "Bash", json!({"command": "ls"}))),
            Some(command("ls"))
        );
        assert!(steps.is_mid_step());
        steps.see(&result("b"));
        assert!(!steps.is_mid_step());
        steps.take_up("a");
        assert!(steps.is_mid_step());
        assert_eq!(steps.now(), Some(command("npm run dev")));
        steps.leave("a");
        steps.see(&result("a"));
        steps.leave("a");
        steps.see(&tool("c", "Bash", json!({"command": "ls"})));
        assert!(steps.is_mid_step(), "only what runs can be left");
        steps.leave("c");
        steps.clear();
        steps.see(&tool("d", "Bash", json!({"command": "ls"})));
        assert!(steps.is_mid_step(), "nor is any left once the turn is over");
    }
}
