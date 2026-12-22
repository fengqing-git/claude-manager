//! How each kind of agent is started for a task (`docs/delegation.md`〈這台電腦上的 agent〉):
//! never asking and never sandboxed, events on stdout, the text on stdin. Only Claude Manager
//! and the user choose arguments; what a lead sends is never one.

use std::path::Path;

use cm_proto::HostAgentKind;

use super::Agent;

/// The model and reasoning effort of a task; `None` leaves the agent's own setting.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Choice<'a> {
    pub(crate) model: Option<&'a str>,
    pub(crate) effort: Option<&'a str>,
}

/// A model, effort or tier as an argument may hold it: it begins with a letter or digit, so that
/// it is never an option, and ends no string it is written into; another leaves the agent's own
/// setting.
pub(crate) fn value(value: Option<&str>) -> Option<&str> {
    let found = value.filter(|value| is_value(value));
    if found.is_none() && value.is_some() {
        tracing::warn!("a model, effort or tier that is none was left out");
    }
    found
}

/// Whether [`value`] passes it on.
pub(crate) fn is_value(value: &str) -> bool {
    value.starts_with(|first: char| first.is_ascii_alphanumeric())
        && !value
            .chars()
            .any(|character| character.is_control() || matches!(character, '"' | '\\'))
}

/// Whether a run is given its task's model at all ([`arguments`]): a custom program gets its own
/// arguments alone. Which ones a catalog CLI takes, its entry says.
pub(crate) fn takes_model(kind: HostAgentKind) -> bool {
    match kind {
        HostAgentKind::Codex
        | HostAgentKind::ClaudeCode
        | HostAgentKind::Gemini
        | HostAgentKind::Antigravity
        | HostAgentKind::Cli => true,
        HostAgentKind::Custom => false,
    }
}

/// The same of its effort, for which Gemini CLI has no option either.
pub(crate) fn takes_effort(kind: HostAgentKind) -> bool {
    match kind {
        HostAgentKind::Codex
        | HostAgentKind::ClaudeCode
        | HostAgentKind::Antigravity
        | HostAgentKind::Cli => true,
        HostAgentKind::Gemini | HostAgentKind::Custom => false,
    }
}

/// What one run sends: the first one, or one that goes on from an earlier run.
pub(crate) enum Turn<'a> {
    Fresh {
        task: &'a str,
    },
    Again {
        /// The conversation to continue; `None` for a custom agent.
        session: Option<&'a str>,
        message: &'a str,
        /// A custom agent runs the task again with what it reported last time.
        task: Option<&'a str>,
        previous: Option<&'a str>,
        /// Image files that go with the message, for an agent that takes them as arguments.
        images: &'a [String],
    },
}

/// How an agent reaches the lead that handed it the task: `cm team-task <job>
/// <token>` as an MCP server named `task`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TaskTools<'a> {
    pub(crate) cm: &'a str,
    pub(crate) job: &'a str,
    pub(crate) token: &'a str,
}

/// What was written to files for one run of a catalog CLI.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Files<'a> {
    /// Its text, when that cannot go on the command line.
    pub(crate) text: Option<&'a Path>,
    /// Its model and effort, when it takes them from a file.
    pub(crate) choice: Option<&'a Path>,
}

/// The program's arguments and its stdin for one run. A catalog CLI's come from its entry and
/// name its `files`. Claude Code and Codex also get `tools`; other agents have no clean way to
/// take an MCP server.
pub(crate) fn launch(
    agent: &Agent,
    choice: Choice<'_>,
    turn: &Turn<'_>,
    instructions: &str,
    worktree: &str,
    files: Files<'_>,
    tools: Option<TaskTools<'_>>,
) -> (Vec<String>, String) {
    match agent.cli {
        Some(cli) => cli.launch(choice, &text(agent.kind, turn, instructions), files),
        None => {
            let mut args = arguments(agent, choice, turn, instructions, worktree);
            if let Some(tools) = tools {
                add_tools(agent.kind, turn, &mut args, tools);
            }
            (args, input(agent.kind, turn, instructions))
        }
    }
}

/// Adds the `task` MCP server in the agent's own way: Claude Code's `--mcp-config` (with its
/// tool allowed), Codex's `-c mcp_servers.task.*` ahead of the positional arguments.
fn add_tools(kind: HostAgentKind, turn: &Turn<'_>, args: &mut Vec<String>, tools: TaskTools<'_>) {
    match kind {
        HostAgentKind::ClaudeCode => {
            let config = serde_json::json!({"mcpServers": {"task": {
                "type": "stdio",
                "command": tools.cm,
                "args": ["team-task", tools.job, tools.token],
            }}});
            // The `=` form: these options take any number of values otherwise.
            args.push(format!("--mcp-config={config}"));
            args.push(format!("--allowedTools={}", crate::crew::TASK_ALLOW_RULE));
        }
        // TOML literal strings take any character but `'` and line breaks.
        HostAgentKind::Codex
            if [tools.cm, tools.job, tools.token]
                .iter()
                .all(|part| !part.contains(['\'', '\n', '\r'])) =>
        {
            let is_resume = matches!(
                turn,
                Turn::Again {
                    session: Some(_),
                    ..
                }
            );
            // `-` and, when it resumes, the conversation come last.
            let at = args.len().saturating_sub(if is_resume { 2 } else { 1 });
            let settings = [
                "-c".to_owned(),
                format!("mcp_servers.task.command='{}'", tools.cm),
                "-c".to_owned(),
                format!(
                    "mcp_servers.task.args=['team-task','{}','{}']",
                    tools.job, tools.token
                ),
            ];
            args.splice(at..at, settings);
        }
        _ => {}
    }
}

/// The program's arguments; `choice` is the task's model and effort (the agent's own when
/// `None`).
fn arguments(
    agent: &Agent,
    choice: Choice<'_>,
    turn: &Turn<'_>,
    instructions: &str,
    worktree: &str,
) -> Vec<String> {
    let (session, images) = match turn {
        Turn::Again {
            session: Some(session),
            images,
            ..
        } => (Some(*session), *images),
        _ => (None, &[][..]),
    };
    let (model, effort) = (value(choice.model), value(choice.effort));
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));
    match agent.kind {
        HostAgentKind::Codex => {
            match session {
                Some(_) => push(&["exec", "resume"]),
                None => push(&["exec"]),
            }
            push(&[
                "--json",
                "--dangerously-bypass-approvals-and-sandbox",
                "--skip-git-repo-check",
            ]);
            // `exec resume` has no `-C`: the working folder is the worktree already.
            if session.is_none() {
                push(&["-C", worktree]);
            }
            if let Some(model) = model {
                push(&["-m", model]);
            }
            if let Some(effort) = effort {
                // A TOML string, as `-c` reads its value.
                let setting = format!("model_reasoning_effort=\"{effort}\"");
                push(&["-c", &setting]);
            }
            // `exec resume` takes one file per `--image`.
            for image in images {
                push(&["--image", image]);
            }
            if let Some(session) = session {
                push(&[session]);
            }
            push(&["-"]);
        }
        HostAgentKind::ClaudeCode => {
            // stream-json input keeps stdin open for the messages the user sends meanwhile.
            push(&[
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--permission-mode",
                "bypassPermissions",
                "--input-format",
                "stream-json",
                "--replay-user-messages",
            ]);
            // Its list's `default` is its own setting.
            if let Some(model) = model.filter(|model| *model != crate::team::models::CLAUDE_DEFAULT)
            {
                push(&["--model", model]);
            }
            if let Some(effort) = effort {
                push(&["--effort", effort]);
            }
            if let Some(session) = session {
                push(&["--resume", session]);
            }
            push(&["--append-system-prompt", instructions]);
        }
        HostAgentKind::Gemini => {
            push(&["--output-format", "stream-json", "--yolo"]);
            if let Some(model) = model {
                push(&["--model", model]);
            }
            if let Some(session) = session {
                push(&["--resume", session]);
            }
        }
        HostAgentKind::Antigravity => {
            // `--print=` takes the text from stdin as stream-json; a task's text never
            // expands into a slash command or skill.
            push(&[
                "--print=",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--dangerously-skip-permissions",
                "--disable-slash-commands",
            ]);
            if let Some(model) = model {
                push(&["--model", model]);
            }
            if let Some(effort) = effort {
                push(&["--effort", effort]);
            }
            if let Some(session) = session {
                push(&["--conversation", session]);
            }
        }
        HostAgentKind::Custom => args.extend(agent.args.iter().cloned()),
        // A catalog CLI's arguments come from its entry (`launch`).
        HostAgentKind::Cli => {}
    }
    args
}

/// The text on stdin. Claude Code gets the instructions as a system prompt; the others get
/// them ahead of the task, and a conversation that goes on already has them. Antigravity reads
/// it as one stream-json `user` message.
fn input(kind: HostAgentKind, turn: &Turn<'_>, instructions: &str) -> String {
    let text = text(kind, turn, instructions);
    if kind == HostAgentKind::Antigravity {
        let message = serde_json::json!({"event": "user", "message": {"content": text}});
        return format!("{message}\n");
    }
    text
}

/// What one run is told: the instructions and the task, the last report and the follow-up
/// when it runs again, or just the message a conversation goes on with.
pub(crate) fn text(kind: HostAgentKind, turn: &Turn<'_>, instructions: &str) -> String {
    match turn {
        Turn::Fresh { task } if kind == HostAgentKind::ClaudeCode => (*task).to_owned(),
        Turn::Fresh { task } => format!("{instructions}\n\n## Task\n\n{task}"),
        Turn::Again {
            task: Some(task),
            previous,
            message,
            ..
        } => {
            let mut text = format!("{instructions}\n\n## Task\n\n{task}");
            if let Some(previous) = previous.filter(|previous| !previous.trim().is_empty()) {
                text.push_str("\n\n## What you reported last time\n\n");
                text.push_str(previous);
            }
            text.push_str("\n\n## Follow-up\n\n");
            text.push_str(message);
            text
        }
        Turn::Again { message, .. } => (*message).to_owned(),
    }
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
