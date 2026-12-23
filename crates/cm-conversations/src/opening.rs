//! What a conversation opened with, which names it: the first message a person wrote or, while
//! nobody wrote one, the first command of theirs that Claude answered. Claude Code writes a
//! slash command down in tags of its own (`<command-name>` and the like), and shell input as
//! `<bash-input>`; a command it carried out itself, such as `/model`, has no reply after it.
//! The Linux list helper (`cm-instance`'s `list.py`) and the guest's `history.py` decide the
//! same way.

use serde_json::Value;

use crate::prompt::{is_from_elsewhere, is_truthy, person_prompt, sent};
use crate::title::{MAX_TITLE, PromptTitle, prompt_title};
use crate::transcript::one_line;

/// Tags the record of a slash command starts with.
const COMMAND_TAGS: [&str; 3] = ["command-name", "command-message", "command-args"];
const SHELL_TAG: &str = "bash-input";
/// The model Claude Code names on a reply it made up itself.
const SYNTHETIC_MODEL: &str = "<synthetic>";

/// How far the look for it got, record by record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Opening {
    #[default]
    Nothing,
    /// The last command given; Claude has not answered any.
    Asked(PromptTitle),
    /// Claude answered a command, which names the conversation until someone writes.
    Command,
    /// Someone wrote: nothing later changes the name.
    Message,
}

impl Opening {
    pub(crate) fn is_message(&self) -> bool {
        *self == Self::Message
    }

    /// Takes in the next record: the name it gives the conversation, if it gives one.
    pub(crate) fn see(&mut self, record: &Value) -> Option<PromptTitle> {
        if self.is_message() {
            return None;
        }
        if let Some(text) = person_prompt(record) {
            *self = Self::Message;
            return Some(prompt_title(&text));
        }
        if *self == Self::Command {
            return None;
        }
        if is_from_elsewhere(record) {
            // What Claude says next answers this, and no command before it.
            *self = Self::Nothing;
            return None;
        }
        if let Some(title) = sent(record).and_then(|(text, _)| command_title(&text)) {
            *self = Self::Asked(title);
            return None;
        }
        self.answer(record)
    }

    /// Takes in a record too long to be read whole, by what its start says. While nothing else
    /// names the conversation it counts as a message, whatever it is: leaving the conversation
    /// out would lose it.
    pub(crate) fn see_start(&mut self, start: &Value) -> Option<PromptTitle> {
        let title = self.see(start);
        if title.is_none() && !matches!(self, Self::Command | Self::Message) {
            *self = Self::Message;
            return Some(PromptTitle::default());
        }
        title
    }

    /// Takes in whole records from after those seen, only for whether Claude answered there.
    pub(crate) fn see_replies(&mut self, records: &[u8]) -> Option<PromptTitle> {
        if !matches!(self, Self::Asked(_)) {
            return None;
        }
        String::from_utf8_lossy(records)
            .lines()
            .filter(|line| line.contains("\"assistant\""))
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find_map(|record| self.answer(&record))
    }

    fn answer(&mut self, record: &Value) -> Option<PromptTitle> {
        if let Self::Asked(title) = self
            && is_reply(record)
        {
            let title = std::mem::take(title);
            *self = Self::Command;
            return Some(title);
        }
        None
    }
}

/// The title of a command by the text Claude Code keeps of it: the command as it was typed, with
/// what a message's title would be of the words after it. `None` for any other text.
pub fn command_title(text: &str) -> Option<PromptTitle> {
    let text = text.trim_start();
    let starts_with = |tag: &str| text.starts_with(&format!("<{tag}>"));
    let line = if starts_with(SHELL_TAG) {
        format!("! {}", first_line(held(text, SHELL_TAG)?)?)
    } else if COMMAND_TAGS.into_iter().any(starts_with) {
        let name = held(text, "command-name")?.trim().trim_start_matches('/');
        if name.is_empty() {
            return None;
        }
        let typed = held(text, "command-args").unwrap_or_default();
        let words = prompt_title(typed).title;
        // Another command is no title of a message, but it is part of `/loop /review`.
        let words = words.as_deref().or_else(|| {
            let line = first_line(typed)?;
            line.starts_with('/').then_some(line)
        });
        format!("/{name} {}", words.unwrap_or_default())
    } else {
        return None;
    };
    Some(PromptTitle {
        title: Some(one_line(&line, MAX_TITLE)),
        is_paste_only: false,
    })
}

/// What the first `<tag>` in `text` holds, up to the end when nothing closes it.
fn held<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    let end = rest.find(&format!("</{tag}>")).unwrap_or(rest.len());
    Some(&rest[..end])
}

fn first_line(text: &str) -> Option<&str> {
    text.trim().lines().next()
}

/// Whether Claude itself said something or used a tool in this record: not a subagent, and not
/// an error or the placeholder Claude Code writes in its name.
fn is_reply(record: &Value) -> bool {
    let is_flagged = |flag: &str| record.get(flag).is_some_and(is_truthy);
    if record.get("type").and_then(Value::as_str) != Some("assistant")
        || is_flagged("isSidechain")
        || is_flagged("isApiErrorMessage")
    {
        return false;
    }
    let Some(message) = record.get("message") else {
        return false;
    };
    if message.get("model").and_then(Value::as_str) == Some(SYNTHETIC_MODEL) {
        return false;
    }
    let blocks = message.get("content").and_then(Value::as_array);
    blocks.into_iter().flatten().any(|block| {
        let field = |name: &str| block.get(name).and_then(Value::as_str);
        match field("type") {
            Some("text") => field("text").is_some_and(|text| !text.trim().is_empty()),
            Some("tool_use") => field("name").is_some(),
            _ => false,
        }
    })
}

#[cfg(test)]
#[path = "opening_tests.rs"]
mod tests;
