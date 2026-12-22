//! `chat.promptHistory`: Claude Code's own prompt history for a folder, as the message box's ↑
//! walks it. Claude Code writes it itself, the app's messages too, since each goes through the
//! terminal's box (`cm_chat::conversation::delivery`); the daemon never writes to it. It is read
//! as the person in the account's Linux by `read.py`, without following links and within bounds,
//! in pages counted from the history's length at the first, so prompts sent meanwhile don't shift
//! them. What it holds is the person's words: they go to the app and are never logged.

#[cfg(test)]
mod tests;

use std::time::Duration;

use cm_proto::chat::limits::MAX_SEND_CHARS;
use cm_proto::{ApiError, PROMPT_HISTORY_DEPTH, PROMPT_HISTORY_PAGE, PromptHistoryPage};
use serde::Deserialize;

use crate::runtime::Account;

const READ: &str = include_str!("read.py");
const READ_TIME: Duration = Duration::from_secs(20);
/// What a page may print: `read.py` stops a page well before this.
const MAX_OUTPUT: usize = 8 * 1024 * 1024;

/// Where a page starts: the history's length when the first was read, and how many of the
/// prompts found there the pages before went through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cursor {
    end: u64,
    walked: usize,
}

impl Cursor {
    fn parse(text: &str) -> Option<Self> {
        let (end, walked) = text.split_once('.')?;
        let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !is_number(end) || !is_number(walked) {
            return None;
        }
        let cursor = Self {
            end: end.parse().ok()?,
            walked: walked.parse().ok()?,
        };
        (cursor.walked <= PROMPT_HISTORY_DEPTH).then_some(cursor)
    }

    fn word(self) -> String {
        format!("{}.{}", self.end, self.walked)
    }
}

/// What `read.py` prints.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Printed {
    prompts: Vec<String>,
    end: u64,
    walked: usize,
    more: bool,
}

/// A page of the prompts sent in `folder` of `linux`, its `session`'s first.
pub(super) async fn page(
    linux: &Account,
    folder: &str,
    session: Option<&str>,
    after: Option<&str>,
) -> Result<PromptHistoryPage, ApiError> {
    let after = match after.map(Cursor::parse) {
        Some(None) => return Err(ApiError::invalid_request("after is not valid")),
        cursor => cursor.flatten(),
    };
    let output = linux
        .service_output(argv(folder, session, after), MAX_OUTPUT, READ_TIME)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "could not read Claude Code's prompt history");
            ApiError::internal("could not read Claude Code's prompt history")
        })?;
    parse(&output).ok_or_else(|| {
        tracing::warn!(
            bytes = output.len(),
            "Claude Code's prompt history was not read"
        );
        ApiError::internal("could not read Claude Code's prompt history")
    })
}

fn argv(folder: &str, session: Option<&str>, after: Option<Cursor>) -> Vec<String> {
    let end = after
        .map(|cursor| cursor.end.to_string())
        .unwrap_or_default();
    let walked = after.map_or(0, |cursor| cursor.walked);
    [
        "python3",
        "-I",
        "-c",
        READ,
        folder,
        session.unwrap_or_default(),
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([
        end,
        walked.to_string(),
        PROMPT_HISTORY_DEPTH.to_string(),
        PROMPT_HISTORY_PAGE.to_string(),
        MAX_SEND_CHARS.to_string(),
    ])
    .collect()
}

fn parse(output: &[u8]) -> Option<PromptHistoryPage> {
    let printed: Printed = serde_json::from_slice(output).ok()?;
    if printed.walked > PROMPT_HISTORY_DEPTH || printed.prompts.len() > PROMPT_HISTORY_PAGE {
        return None;
    }
    let next = printed.more.then_some(Cursor {
        end: printed.end,
        walked: printed.walked,
    });
    Some(PromptHistoryPage {
        prompts: printed.prompts,
        next: next.map(Cursor::word),
    })
}
