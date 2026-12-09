//! What a member's tools are, as its program sees them.

use serde_json::{Value, json};

/// Options one question offers at most.
pub(super) const MAX_OPTIONS: usize = 6;

/// Leaves out an empty `required`, and `additionalProperties` of a tool without arguments, to keep
/// the definitions small.
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    let takes_none = properties
        .as_object()
        .is_some_and(serde_json::Map::is_empty);
    let mut schema = json!({"type": "object", "properties": properties});
    if !takes_none {
        schema["additionalProperties"] = json!(false);
    }
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    json!({"name": name, "description": description, "inputSchema": schema})
}

/// The tools of a member on this computer (`is_here`), or in its account's Linux, where its
/// commands run: there the host server's jobs stand for `job`.
pub(super) fn definitions_for(is_here: bool) -> Value {
    let mut tools = definitions();
    if !is_here && let Value::Array(tools) = &mut tools {
        tools.retain(|tool| tool["name"] != "job");
    }
    tools
}

pub(super) fn definitions() -> Value {
    let text = || json!({"type": "string"});
    Value::Array(vec![
        tool(
            "report",
            "Reports that the task is done, or cannot be done. Call it once, at the end; then end your turn.",
            json!({
                "standing": {"type": "string", "enum": ["done", "unverified", "waiting_external", "needs_decision", "failed"]},
                "conclusion": {"type": "string", "description": "What came of it, at most 200 characters."},
                "evidence": {"type": "array", "items": text(), "maxItems": 10, "description": "What shows it: what you ran, what it said."},
                "next_step": text(),
                "for_lead": {"type": "string", "description": "What the pilot must know or do."},
                "for_boss": {"type": "string", "description": "What only the person can decide or do; shown to them."},
                "report": {"type": "string", "description": "The whole report in Markdown, at most 30,000 characters."},
                "files": {"type": "array", "items": text(), "description": "Files to open: in the project, not in a worktree (copy into .claude/crew-files/<task>/); not the code you changed."},
                "verdict": {"type": "string", "enum": ["ready", "fix_then_merge"], "description": "Of a review."},
                "comments": {"type": "array", "maxItems": 50, "description": "Of a review: what to fix.", "items": {"type": "object", "properties": {"file": text(), "line": {"type": "integer"}, "text": text(), "test": {"type": "string", "description": "A test that fails because of it."}}, "required": ["file", "text"], "additionalProperties": false}},
            }),
            &["standing", "conclusion"],
        ),
        tool(
            "ask",
            "Asks instead of guessing, when you lack a decision or material. Then end your turn: the answer is your next message. to: lead (the pilot, the default), or you (the person, for what only a person can decide or give). For a command you may not run yourself, give command and summary and say why in question; it is approved or refused.",
            json!({
                "question": text(),
                "options": {"type": "array", "items": text(), "maxItems": MAX_OPTIONS},
                "to": {"type": "string", "enum": ["lead", "you"]},
                "command": {"type": "string", "description": "The exact command."},
                "summary": {"type": "string", "description": "Required with command: what it reads, writes and risks, in the person's language; at most 400 characters."},
            }),
            &["question"],
        ),
        tool(
            "wait",
            "Waits for something outside your work without holding your seat: end your turn after it, and you go on when it happens or the time runs out. Give exactly one of at, after_minutes, file, files (any of them), log with contains, pid, job.",
            json!({
                "at": {"type": "string", "description": "RFC 3339 time."},
                "after_minutes": {"type": "integer", "minimum": 1},
                "file": {"type": "string", "description": "A project file that appears or changes."},
                "files": {"type": "array", "items": text()},
                "log": {"type": "string", "description": "A file that comes to hold contains."},
                "contains": text(),
                "pid": {"type": "integer", "description": "A process of your detached host job that ends."},
                "job": {"type": "string", "description": "A host job of yours that ends."},
                "hours": {"type": "integer", "minimum": 1, "maximum": 168, "description": "Given up after; 24 by default."},
                "note": {"type": "string", "description": "What you do then."},
            }),
            &[],
        ),
        tool(
            "job",
            "Runs a command in the background: it outlives your turn, the pilot sees it, its end wakes you. Your rules for commands hold. op: start (command; in your folder), list, stop (id).",
            json!({
                "op": {"type": "string", "enum": ["start", "list", "stop"]},
                "command": text(),
                "id": text(),
            }),
            &[],
        ),
        tool(
            "note",
            "One line on where you are, for the people watching. It wakes nobody.",
            json!({"text": text()}),
            &["text"],
        ),
        tool(
            "machines",
            "This computer's build slots and the project's machines: who holds them, who queues, disks.",
            json!({}),
            &[],
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_are_few_and_small() {
        let definitions = definitions();
        let names: Vec<&str> = definitions
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["report", "ask", "wait", "job", "note", "machines"]);
        let bytes = definitions.to_string().len();
        assert!(bytes < 4 * 1024, "{bytes} bytes");
        let there = definitions_for(false);
        let names: Vec<&str> = there
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["report", "ask", "wait", "note", "machines"]);
        assert_eq!(definitions_for(true), definitions);
    }
}
