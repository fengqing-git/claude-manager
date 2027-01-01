//! `run_command`, as Claude's `Bash` shows one. What it gave back stands behind lines of `agy`'s
//! own, and nothing of it comes before its end.

use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{ToolCall, ToolDetail, ToolState};
use serde_json::{Value, json};

use crate::agy::call::Call;
use crate::agy::wire::text;

/// What the detail holds of an output, its start, as the bridge's plugin bounds Claude's.
const MAX_STDOUT_CHARS: usize = 65_536;
const OUTPUT: &str = "Command output:\n";
const NO_OUTPUT: &str = "No output from the command.";
const STOPPED: &str = "Command was terminated by signal or canceled.";

pub(super) fn input_of(call: &Call) -> Value {
    json!({
        "command": call.args.get("CommandLine"),
        "description": call.args.get("toolSummary"),
    })
}

/// How the command ended, noted in `shown`, and what it gave back.
pub(super) fn end(call: &Call, shown: &mut ToolCall) -> String {
    let Some(said) = text(&call.output, "output") else {
        return call.words();
    };
    let (head, output) = split(said);
    let output = output.replace("\r\n", "\n");
    let exit = call.output.get("exit_code").and_then(Value::as_i64);
    if head.contains(STOPPED) {
        shown.state = ToolState::Stopped;
        return output;
    }
    match exit {
        Some(code) if code > 0 => {
            shown.state = ToolState::Error;
            // In the words Claude's `Bash` has for it.
            format!("Exit code {code}\n{output}").trim_end().to_owned()
        }
        _ => {
            if shown.state == ToolState::Done {
                shown.detail = Some(detail_of(&output));
            }
            output
        }
    }
}

/// `agy`'s own lines, and the command's. What has none of `agy`'s is all the command's.
fn split(said: &str) -> (&str, &str) {
    let is_own = |head: &str| {
        let lines = head.lines().filter(|line| !line.is_empty());
        lines.into_iter().all(|line| {
            line.starts_with("Command exited with code ")
                || line.starts_with("Duration: ")
                || line == STOPPED
        })
    };
    let at = said.find(OUTPUT).filter(|at| is_own(&said[..*at]));
    if let Some(at) = at {
        return (&said[..at], &said[at + OUTPUT.len()..]);
    }
    match said.strip_suffix(NO_OUTPUT) {
        Some(head) if is_own(head) => (head, ""),
        _ if is_own(said) => (said, ""),
        _ => ("", said),
    }
}

fn detail_of(output: &str) -> ToolDetail {
    let stdout = cut_chars(output, MAX_STDOUT_CHARS);
    let left = output[stdout.len()..].chars().count();
    ToolDetail::Bash {
        stdout: stdout.to_owned(),
        stderr: String::new(),
        is_interrupted: false,
        note: String::new(),
        cut_chars: u32::try_from(left).unwrap_or(u32::MAX),
    }
}
