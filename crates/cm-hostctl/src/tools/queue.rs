//! `build_queue`: which builds run on this computer and which wait for a slot. Read only.

use serde::Deserialize;
use serde_json::Value;

use super::shell::empty_schema;
use super::{Tool, ToolResult, parse, text};
use crate::build_slots::{Entry, QueueState, SLOTS, duration_text};
use crate::context::Context;

pub(super) const TOOLS: &[Tool] = &[Tool {
    name: "build_queue",
    description: "Show which builds, test suites and package installs run on this computer and \
        which wait for one of the two build slots all Claude Manager accounts share, first in \
        line first. Of other accounts' builds only the place in line and how long are shown. \
        Read only. Commands that local agents or the user run themselves do not queue and are \
        not shown.",
    schema: empty_schema,
}];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    if name != "build_queue" {
        return None;
    }
    Some(match parse::<NoArguments>(arguments) {
        Ok(_) => queue(context).await,
        Err(error) => Err(error),
    })
}

async fn queue(context: &Context) -> ToolResult {
    let Some(slots) = &context.build_slots else {
        return text("this connection has no shared build slots; builds do not queue");
    };
    text(shown(&slots.state().await?))
}

fn shown(state: &QueueState) -> String {
    let mut lines = vec![format!(
        "{} of {SLOTS} build slots in use",
        state.running.len().min(SLOTS)
    )];
    for entry in &state.running {
        lines.push(format!("running: {}", line(entry)));
    }
    if state.waiting.is_empty() {
        lines.push("nothing is waiting".to_owned());
    }
    for (index, entry) in state.waiting.iter().enumerate() {
        lines.push(format!("waiting #{}: {}", index + 1, line(entry)));
    }
    lines.push(
        "Commands that local agents or the user run themselves do not queue and are not shown."
            .to_owned(),
    );
    lines.join("\n")
}

fn line(entry: &Entry) -> String {
    // Another account's folders and commands are not this one's to read.
    let (who, folder, command) = if entry.is_own {
        (&*entry.who, &*entry.folder, &*entry.command)
    } else {
        ("another account", "", "")
    };
    let mut parts = vec![who.to_owned()];
    if let Some(millis) = entry.for_millis {
        parts.push(format!("for {}", duration_text(millis)));
    }
    if !folder.is_empty() {
        parts.push(format!("in {folder}"));
    }
    if !command.is_empty() {
        parts.push(format!("`{command}`"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_running_then_waiting_in_order() {
        let entry = |who: &str, is_own: bool, command: &str| Entry {
            who: who.to_owned(),
            is_own,
            folder: "/Users/someone/app".to_owned(),
            command: command.to_owned(),
            for_millis: Some(65_000),
        };
        let own = "another Claude session of this account";
        let state = QueueState {
            running: vec![entry(own, true, "cargo test")],
            waiting: vec![entry("account B", false, "pnpm build")],
        };
        let shown = shown(&state);
        assert!(shown.starts_with("1 of 2 build slots in use\n"), "{shown}");
        assert!(
            shown.contains(&format!(
                "running: {own} · for 1 min · in /Users/someone/app · `cargo test`"
            )),
            "{shown}"
        );
        assert!(
            shown.contains("\nwaiting #1: another account · for 1 min\n"),
            "{shown}"
        );
        assert!(
            !shown.contains("pnpm") && !shown.contains("account B"),
            "{shown}"
        );
        assert!(shown.ends_with("are not shown."), "{shown}");
    }
}
