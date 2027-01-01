//! What agy has of the build guard and of plan mode (docs/agy.md): a hook of the app's own plugin
//! asks `agy-guard` before each tool. It goes by the same rules and the same choice as the other
//! agents' hooks, from the guard that every boot puts in place; and while a conversation plans, it
//! turns away what is not known only to look, as agy itself just asks the model not to change
//! anything.

use cm_model::BuildPlace;
use serde_json::{Value, json};

/// Where `agy-guard` and the program it asks are put in Linux.
pub(crate) const AGY_GUARD: &str = "/usr/local/libexec/cm/agy-guard";
pub(crate) const AGY_GUARD_PROGRAM: &str = "/usr/local/libexec/cm/agy-guard.py";
/// More than the program is given (`agy-guard`): agy runs a tool whose hook takes too long.
const HOOK_TIMEOUT_S: u32 = 15;

/// `agy-guard`, without the line it is known by.
pub(crate) const AGY_GUARD_TEXT: &str = include_str!("agy-guard");

/// The program behind it.
pub(crate) fn agy_guard_program() -> String {
    [
        include_str!("reading.py"),
        include_str!("looking.py"),
        include_str!("agy_guard.py"),
    ]
    .concat()
}

/// `hooks.json` of the plugin; `name` is what agy knows its hooks by.
pub(crate) fn agy_hooks(name: &str) -> Value {
    json!({
        name: {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{
                    "type": "command",
                    "command": AGY_GUARD,
                    "timeout": HOOK_TIMEOUT_S,
                }],
            }],
        },
    })
}

/// What Claude and Codex hear of where builds run as a session starts (`tell` in guard.py), in the
/// words for agy.
pub(crate) fn agy_told(place: BuildPlace) -> String {
    let host = if cfg!(windows) { "Windows PC" } else { "Mac" };
    match place {
        BuildPlace::Host => format!(
            "In this account, builds, test suites and package installs run on the user's {host}, \
             not in this Linux VM, which only runs agy: use mcp__host__run (or \
             mcp__host__job_start and mcp__host__job_read for long runs) with cwd set to the \
             folder you work in. Such commands in run_command are refused. Git and light file \
             commands stay in run_command. Here these are tools of the MCP server \
             claude-manager_host: call them with call_mcp_tool, as ToolName run, job_start and \
             job_read."
        ),
        BuildPlace::Linux => "In this account, builds, test suites and package installs run in \
             this Linux VM: run them with run_command here as usual, not with the host tools, \
             unless the user asks."
            .to_owned(),
    }
}
