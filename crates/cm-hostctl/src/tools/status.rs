//! `status`: what this computer is and what Claude may do on it.

use serde::Deserialize;
use serde_json::Value;

use super::shell::empty_schema;
use super::{Tool, ToolResult, parse, text};
use crate::context::Context;
use crate::shell::shell_name;

pub(super) const TOOLS: &[Tool] = &[Tool {
    name: "status",
    description: "Describe this computer: operating system, displays, whether the screen is \
        locked, missing permissions, the shell commands use, the session's working folder and \
        running jobs.",
    schema: empty_schema,
}];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    if name != "status" {
        return None;
    }
    Some(match parse::<NoArguments>(arguments) {
        Ok(_) => status(context).await,
        Err(error) => Err(error),
    })
}

async fn status(context: &Context) -> ToolResult {
    let (system, permissions, displays, screen) = context
        .desktop
        .call(|desktop| {
            (
                desktop.system(),
                desktop.permissions(),
                desktop.displays(),
                desktop.ensure_screen(),
            )
        })
        .await?;
    let mut lines = vec![
        format!("computer: {} ({})", system.os, system.machine),
        format!("shell: {}", shell_name()),
        format!("working folder: {}", context.folder.display()),
    ];
    if let Some(account) = &context.account {
        lines.push(format!("controlled from Claude Manager account: {account}"));
    }
    match displays {
        Ok(displays) => {
            lines.push(format!("displays: {}", displays.len()));
            if let Err(error) = screen {
                lines.push(format!("screen: out of reach ({error})"));
            }
        }
        Err(error) => lines.push(format!("displays: unavailable ({error})")),
    }
    for (name, state) in [
        (
            "Screen Recording (screenshots)",
            permissions.screen_recording,
        ),
        (
            "Accessibility (input, interface)",
            permissions.accessibility,
        ),
    ] {
        if let Some(is_granted) = state {
            lines.push(format!(
                "{name}: {}",
                if is_granted {
                    "allowed"
                } else {
                    "NOT allowed — ask the user to allow Claude Manager in System Settings › Privacy & Security"
                }
            ));
        }
    }
    lines.push(format!("running jobs: {}", context.jobs.running_count()));
    text(lines.join("\n"))
}
