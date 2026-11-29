//! The account's own instructions for Claude Code: `~/.claude/CLAUDE.md` of the user inside
//! Linux.
//!
//! A Python helper runs as that user over the account's SSH connection, so whatever it
//! creates belongs to the user. It never follows a symbolic link, replaces only regular
//! files, and swaps a complete file in with `rename(2)`. A save names the revision (SHA-256
//! of the bytes) it started from; if the file changed meanwhile, as when Claude Code itself
//! added a memory, nothing is written.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// The largest file accepted, in bytes of UTF-8; the helper holds the same limit.
pub const MAX_CLAUDE_INSTRUCTIONS_BYTES: usize = 256 * 1024;
/// Shown until Linux names the user's home folder.
const UNRESOLVED_PATH: &str = "~/.claude/CLAUDE.md";
const SCRIPT: &str = include_str!("instructions.py");
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_HEADER: usize = 4 * 1024;
const MAX_HOME_LEN: usize = 1024;

/// What `~/.claude/CLAUDE.md` holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeInstructions {
    /// Inside Linux, such as `/home/george/.claude/CLAUDE.md`.
    pub path: String,
    /// `None` when there is no file.
    pub content: Option<String>,
}

impl ClaudeInstructions {
    /// Names this content for a later save; `None` when there is no file.
    pub fn revision(&self) -> Option<String> {
        self.content
            .as_deref()
            .map(|content| revision(content.as_bytes()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Report {
    Missing { home: String },
    Present { home: String },
    Changed { home: String },
    Saved { home: String },
    Refused { home: String, reason: Refusal },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Refusal {
    /// `~/.claude` is a link or not a folder.
    Folder,
    /// `~/.claude` belongs to another user.
    Owner,
    Link,
    /// A folder, pipe, or device where the file should be.
    Special,
    Size,
}

pub(crate) async fn read(inner: &Arc<Inner>) -> Result<ClaudeInstructions> {
    let client = inner.ready_machine()?.connected_client().await?;
    let output = client
        .run_with_input(&command("read"), Bytes::new(), options())
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(failed("reading CLAUDE.md", &output.stderr_text()));
    }
    parse_read(&output.stdout)
}

/// Replaces the file with `content` if it still holds what `expected` names (`None`: no
/// file). Runs to the end even if the caller gives up, so a save is never cut short.
pub(crate) async fn write(
    inner: &Arc<Inner>,
    content: String,
    expected: Option<String>,
) -> Result<ClaudeInstructions> {
    let input = request(&content, expected.as_deref())?;
    let client = inner.ready_machine()?.connected_client().await?;
    let hold = inner.activity.hold();
    tokio::spawn(async move {
        let _hold = hold;
        let output = client
            .run_with_input(&command("write"), input, options())
            .await?;
        if !output.status.is_success() || output.truncated {
            return Err(failed("saving CLAUDE.md", &output.stderr_text()));
        }
        parse_write(&output.stdout, content)
    })
    .await
    .map_err(InstanceError::join("saving CLAUDE.md"))?
}

/// The helper's input: a JSON line naming the expected revision, then the new bytes.
fn request(content: &str, expected: Option<&str>) -> Result<Bytes> {
    if content.len() > MAX_CLAUDE_INSTRUCTIONS_BYTES {
        return Err(too_large(UNRESOLVED_PATH.to_owned()));
    }
    if content.contains('\0') {
        return Err(InstanceError::InvalidInstructions(
            "contains a NUL character",
        ));
    }
    if expected.is_some_and(|expected| !is_revision(expected)) {
        return Err(InstanceError::InvalidInstructions("malformed revision"));
    }
    let header = serde_json::json!({ "expected": expected }).to_string();
    let mut input = Vec::with_capacity(header.len() + 1 + content.len());
    input.extend_from_slice(header.as_bytes());
    input.push(b'\n');
    input.extend_from_slice(content.as_bytes());
    Ok(Bytes::from(input))
}

fn parse_read(stdout: &[u8]) -> Result<ClaudeInstructions> {
    let (report, body) = split_report(stdout)?;
    match report {
        Report::Missing { home } => Ok(ClaudeInstructions {
            path: path_in(&home)?,
            content: None,
        }),
        Report::Present { home } => {
            let path = path_in(&home)?;
            if body.len() > MAX_CLAUDE_INSTRUCTIONS_BYTES {
                return Err(too_large(path));
            }
            match String::from_utf8(body.to_vec()) {
                Ok(content) if !content.contains('\0') => Ok(ClaudeInstructions {
                    path,
                    content: Some(content),
                }),
                _ => Err(InstanceError::InstructionsUnsupported {
                    path,
                    reason: "text",
                }),
            }
        }
        Report::Refused { home, reason } => Err(refused(path_in(&home)?, reason)),
        Report::Changed { .. } | Report::Saved { .. } => Err(unexpected("reading CLAUDE.md")),
    }
}

fn parse_write(stdout: &[u8], content: String) -> Result<ClaudeInstructions> {
    let (report, rest) = split_report(stdout)?;
    if !rest.is_empty() {
        return Err(unexpected("saving CLAUDE.md"));
    }
    match report {
        Report::Saved { home } => Ok(ClaudeInstructions {
            path: path_in(&home)?,
            content: Some(content),
        }),
        Report::Changed { home } => Err(InstanceError::InstructionsChanged {
            path: path_in(&home)?,
        }),
        Report::Refused { home, reason } => Err(refused(path_in(&home)?, reason)),
        Report::Missing { .. } | Report::Present { .. } => Err(unexpected("saving CLAUDE.md")),
    }
}

/// The JSON line the helper starts with, and the bytes after it.
fn split_report(stdout: &[u8]) -> Result<(Report, &[u8])> {
    let end = stdout[..stdout.len().min(MAX_HEADER)]
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or_else(|| unexpected("talking to the CLAUDE.md helper"))?;
    let report = serde_json::from_slice(&stdout[..end])
        .map_err(|_| unexpected("talking to the CLAUDE.md helper"))?;
    Ok((report, &stdout[end + 1..]))
}

/// The file's path from the home folder Linux reported, which must be a plain absolute path.
fn path_in(home: &str) -> Result<String> {
    let is_plain = home.starts_with('/')
        && home.len() <= MAX_HOME_LEN
        && !home.chars().any(char::is_control)
        && !home.split('/').any(|part| part == "..");
    if !is_plain {
        return Err(unexpected("locating CLAUDE.md"));
    }
    Ok(format!("{}/.claude/CLAUDE.md", home.trim_end_matches('/')))
}

fn refused(path: String, reason: Refusal) -> InstanceError {
    let reason = match reason {
        Refusal::Size => return too_large(path),
        Refusal::Folder => "folder",
        Refusal::Owner => "owner",
        Refusal::Link => "link",
        Refusal::Special => "special",
    };
    InstanceError::InstructionsUnsupported { path, reason }
}

fn too_large(path: String) -> InstanceError {
    InstanceError::InstructionsTooLarge {
        path,
        limit: MAX_CLAUDE_INSTRUCTIONS_BYTES,
    }
}

fn revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_revision(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn command(operation: &str) -> String {
    format!("python3 -I -c {} {operation}", cm_guest::quote(SCRIPT))
}

fn options() -> RunOpts {
    RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_CLAUDE_INSTRUCTIONS_BYTES + MAX_HEADER,
        ..RunOpts::default()
    }
}

fn failed(action: &'static str, stderr: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: cm_guest::excerpt(stderr),
    }
}

fn unexpected(action: &'static str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: "unexpected answer from Linux".to_owned(),
    }
}

#[cfg(test)]
mod tests;
