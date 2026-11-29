//! What a subagent ran on, by the guest's `subagents.py`: Claude Code keeps a subagent's
//! conversation in its own file beside the session's, and every reply there names its model
//! and the effort it was asked with. Only that file's end is read.

use std::io::{Read, Seek, SeekFrom};

use cm_chat_proto::ToolDetail;
use serde_json::Value;

use super::record::{SYNTHETIC_MODEL, flag};
use super::storage::Storage;
use super::strings::py_trim;
use crate::transcript::one_line;

/// A subagent's last request sits at the end of its file; past this, its model goes unsaid.
const AGENT_TAIL: u64 = 256 * 1024;
const MAX_MODEL: usize = 200;
const MAX_EFFORT: usize = 40;

/// The model and effort of the latest request the subagent's file kept; `None` when it kept
/// none, or the file cannot be read.
pub(crate) fn run(storage: &Storage, agent: &str) -> Option<ToolDetail> {
    let mut file = storage.subagent(agent).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(AGENT_TAIL)))
        .ok()?;
    let mut data = Vec::new();
    file.take(AGENT_TAIL).read_to_end(&mut data).ok()?;
    let lines: Vec<&[u8]> = data.split(|byte| *byte == b'\n').collect();
    // A window that starts inside a record begins with the next one.
    let whole = if size > AGENT_TAIL {
        lines.get(1..).unwrap_or_default()
    } else {
        &lines[..]
    };
    whole.iter().rev().find_map(|line| said(line))
}

fn said(line: &[u8]) -> Option<ToolDetail> {
    if !line.windows(11).any(|part| part == b"\"assistant\"") {
        return None;
    }
    let record = serde_json::from_slice::<Value>(line).ok()?;
    if record.get("type").and_then(Value::as_str) != Some("assistant")
        || flag(&record, "isApiErrorMessage")
    {
        return None;
    }
    let model = record.get("message")?.get("model")?.as_str()?;
    // A reply the CLI made up itself, such as an error, names no model that ran.
    if py_trim(model).is_empty() || model == SYNTHETIC_MODEL {
        return None;
    }
    let effort = record
        .get("effort")
        .and_then(Value::as_str)
        .map(|effort| one_line(effort, MAX_EFFORT))
        .filter(|effort| !effort.is_empty());
    Some(ToolDetail::Agent {
        model: one_line(model, MAX_MODEL),
        effort,
    })
}
