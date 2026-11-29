//! Which Claude Code conversation handed out each of some tasks (`docs/delegation.md`): a Python
//! helper runs as the account's user and reads its transcripts in `~/.claude/projects` (or
//! `$CLAUDE_CONFIG_DIR/projects`), main and subagent ones, for the `mcp__team__delegate` answer
//! (`mcp__plugin_cm-desktop_team__delegate` in Claude Desktop's Code tab) that names each task. For tasks whose conversation was never named; it only reads.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::Deserialize;

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

const SCRIPT: &str = include_str!("find.py");
/// The helper stops reading after 8 seconds and answers with what it has.
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT: usize = 64 * 1024;
/// Tasks one search asks about; callers ask in turns for more.
pub const MAX_DELEGATION_JOBS: usize = 64;

/// A task and the conversation that handed it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundDelegation {
    pub job: String,
    /// Claude Code's session id, in lower case.
    pub session: String,
    /// More than one conversation holds the answer (a conversation forked after it was
    /// handed out): `session` is the one whose transcript starts earliest.
    pub is_ambiguous: bool,
    /// Handed out from Claude Desktop's Code tab, by the name its plugin gives the tool.
    pub is_desktop: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DelegationSearch {
    pub found: Vec<FoundDelegation>,
    /// Some transcripts were left out or not read to their end.
    pub is_partial: bool,
}

/// Fails when Linux could not search. Only valid task ids are asked about, at most
/// [`MAX_DELEGATION_JOBS`]; with none, Linux is not asked.
pub(crate) async fn find(
    inner: &Arc<Inner>,
    jobs: &[String],
    since_ms: i64,
) -> Result<DelegationSearch> {
    let machine = inner.ready_machine()?;
    let asked = asked_jobs(jobs);
    if asked.is_empty() {
        return Ok(DelegationSearch::default());
    }
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let output = client
        .run_with_input(&command(), Bytes::from(input(&asked, since_ms)), options)
        .await?;
    if !output.status.is_success() {
        return Err(InstanceError::GuestCommand {
            action: "finding the conversations that handed out tasks",
            detail: cm_guest::excerpt(&output.stderr_text()),
        });
    }
    let mut search = parse(&output.stdout, &asked);
    search.is_partial |= output.truncated;
    Ok(search)
}

pub(crate) fn command() -> String {
    format!("python3 -I -c {}", cm_guest::quote(SCRIPT))
}

/// A task id the daemon gives out: `t` and four lowercase letters or digits.
pub fn is_job_id(text: &str) -> bool {
    text.len() == 5
        && text.starts_with('t')
        && text[1..]
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// The valid ids among `jobs`, each once, at most [`MAX_DELEGATION_JOBS`].
pub(crate) fn asked_jobs(jobs: &[String]) -> Vec<String> {
    let mut asked: Vec<String> = Vec::new();
    for job in jobs {
        if asked.len() >= MAX_DELEGATION_JOBS {
            break;
        }
        if is_job_id(job) && !asked.contains(job) {
            asked.push(job.clone());
        }
    }
    asked
}

/// `<since ms>`, then one task id a line.
pub(crate) fn input(asked: &[String], since_ms: i64) -> String {
    let mut input = format!("{since_ms}\n");
    for job in asked {
        let _ = writeln!(input, "{job}");
    }
    input
}

#[derive(Deserialize)]
struct Line {
    job: Option<String>,
    session: Option<String>,
    #[serde(default)]
    ambiguous: bool,
    #[serde(default)]
    desktop: bool,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    partial: bool,
}

/// The helper's lines for the tasks in `asked`; anything else is skipped. An answer without its
/// last line was cut, so it is partial.
pub(crate) fn parse(stdout: &[u8], asked: &[String]) -> DelegationSearch {
    let mut search = DelegationSearch {
        found: Vec::new(),
        is_partial: true,
    };
    for line in stdout.split(|byte| *byte == b'\n') {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            continue;
        };
        if line.done {
            search.is_partial = line.partial;
            break;
        }
        let (Some(job), Some(session)) = (line.job, line.session) else {
            continue;
        };
        let is_new = !search.found.iter().any(|found| found.job == job);
        if is_new && asked.contains(&job) && is_session(&session) {
            search.found.push(FoundDelegation {
                job,
                session,
                is_ambiguous: line.ambiguous,
                is_desktop: line.desktop,
            });
        }
    }
    search
}

/// A session id in lower case, as Claude Code names its transcripts.
fn is_session(id: &str) -> bool {
    cm_conversations::session_of(&format!("{id}.jsonl")).is_some()
        && !id.bytes().any(|byte| byte.is_ascii_uppercase())
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
