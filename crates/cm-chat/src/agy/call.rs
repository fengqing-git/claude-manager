//! A call of a tool, as `agy` tells it piece by piece: what an update leaves out stays as it was.

use cm_chat_proto::Timestamp;
use serde_json::Value;

use super::diff::{self, Diff};
use super::rows::Short;
use super::sessions;
use super::wire::text;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Call {
    pub(crate) id: String,
    /// `agy`'s name of the tool.
    pub(crate) name: String,
    /// What it was given.
    pub(crate) args: Value,
    pub(crate) stage: Stage,
    /// `rawOutput`: words, or an object of the tool's own.
    pub(crate) output: Value,
    /// Words.
    content: Value,
    /// The first file it says it changed.
    pub(crate) written: Option<Written>,
    /// What its row says of `args`, instead of these.
    pub(crate) short: Option<Box<Short>>,
    /// It is over, and all but its name was let go of.
    is_spent: bool,
    /// What was let go of had a file.
    had_file: bool,
    /// `agy`'s own guess at what it does: `read`, `edit`, `execute`, `other`.
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) started_at: Timestamp,
    pub(crate) ended_at: Option<Timestamp>,
    /// The person turned it down here: `agy` does not always say so of it.
    pub(crate) is_denied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Open,
    Completed,
    Failed,
}

/// A file as a call left it. `agy` tells the whole of it, before and after, with every change:
/// nobody keeps that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) path: String,
    pub(crate) is_new_file: bool,
    pub(crate) diff: Diff,
}

impl Written {
    fn read(part: &Value) -> Option<Self> {
        let old = text(part, "oldText");
        let new = text(part, "newText").unwrap_or_default();
        Some(Self {
            path: text(part, "path")?.to_owned(),
            is_new_file: old.is_none(),
            diff: diff::between(old.unwrap_or_default(), new),
        })
    }

    fn bytes(&self) -> usize {
        self.path.len() + self.diff.bytes()
    }
}

impl Call {
    /// By `tool_call`, `tool_call_update`, or the `toolCall` of what it asks.
    pub(crate) fn new(told: &Value, at: Timestamp) -> Option<Self> {
        let mut call = Self {
            id: text(told, "toolCallId")
                .filter(|id| !id.is_empty())?
                .to_owned(),
            name: String::new(),
            args: Value::Null,
            stage: Stage::Open,
            output: Value::Null,
            content: Value::Null,
            written: None,
            short: None,
            is_spent: false,
            had_file: false,
            kind: String::new(),
            title: String::new(),
            started_at: at,
            ended_at: None,
            is_denied: false,
        };
        call.take(told, at);
        Some(call)
    }

    pub(crate) fn take(&mut self, told: &Value, at: Timestamp) {
        if self.is_spent {
            let is_there = |key: &str| told.get(key).is_some_and(|value| !value.is_null());
            let has_args = is_there("rawInput") || is_there("args");
            if !has_args || (self.had_file && !is_there("content")) {
                // All there was to say was said.
                return;
            }
            self.is_spent = false;
        }
        let words = [
            ("name", &mut self.name),
            ("kind", &mut self.kind),
            ("title", &mut self.title),
        ];
        for (key, field) in words {
            if let Some(word) = text(told, key).filter(|word| !word.is_empty()) {
                word.clone_into(field);
            }
        }
        let given = |key: &str| told.get(key).filter(|value| !value.is_null()).cloned();
        if let Some(args) = given("rawInput").or_else(|| given("args")) {
            self.args = args;
            self.short = None;
        }
        if let Some(output) = given("rawOutput") {
            self.output = output;
        }
        if let Some(content) = told.get("content").filter(|content| !content.is_null()) {
            let is_file = |part: &&Value| text(part, "type") == Some("diff");
            let parts = content.as_array().into_iter().flatten();
            let (files, words): (Vec<&Value>, Vec<&Value>) = parts.partition(is_file);
            self.written = files.first().and_then(|file| Written::read(file));
            self.content = words.into_iter().cloned().collect();
        }
        self.stage = match text(told, "status") {
            Some("completed") => Stage::Completed,
            Some("failed") => Stage::Failed,
            _ => self.stage,
        };
        if self.stage != Stage::Open {
            self.ended_at = self.ended_at.or(Some(at));
        }
    }

    pub(crate) fn is_over(&self) -> bool {
        self.stage != Stage::Open
    }

    pub(crate) fn arg(&self, key: &str) -> &str {
        text(&self.args, key).unwrap_or_default()
    }

    /// What it gave back in words; those of its `content` where it has none of its own.
    pub(crate) fn words(&self) -> String {
        if let Some(words) = self.output.as_str() {
            return words.to_owned();
        }
        let parts = self.content.as_array().into_iter().flatten();
        let words = parts.filter_map(|part| text(part.get("content")?, "text"));
        words.collect::<Vec<_>>().join("\n")
    }

    pub(crate) fn has_no_words(&self) -> bool {
        let printed = text(&self.output, "output").unwrap_or_default();
        printed.is_empty() && self.words().is_empty()
    }

    /// Its row says all of it: until it is told whole once more, that stands.
    pub(crate) fn spend(&mut self) {
        self.args = Value::Null;
        self.output = Value::Null;
        self.content = Value::Null;
        self.had_file |= self.written.take().is_some();
        self.is_spent = true;
    }

    pub(crate) fn is_spent(&self) -> bool {
        self.is_spent
    }

    /// What its row says of what it was given is enough from now on.
    pub(crate) fn shorten(&mut self, servers: &[String]) {
        // A start's card has the whole task on it.
        if self.short.is_none() && !sessions::is_start(self, servers) {
            self.short = Some(Box::new(Short::of(self, servers)));
            self.args = Value::Null;
        }
    }

    /// The person, or a rule or hook of theirs, turned it down: it never ran.
    pub(crate) fn is_refused(&self) -> bool {
        const REFUSED: [&str; 2] = ["permission check failed", "tool call denied"];
        let words = self.words();
        let is_said = REFUSED.iter().any(|start| words.starts_with(start));
        match self.stage {
            Stage::Open => self.is_denied,
            Stage::Failed => self.is_denied || is_said,
            Stage::Completed => false,
        }
    }

    /// Whether its command is to run outside the sandbox `agy` itself has for commands. 1.6.6
    /// takes nothing but `true` and `false` here, and that only while its sandbox is on: whatever
    /// else may come one day counts as a yes.
    pub(crate) fn leaves_sandbox(&self) -> bool {
        let said = self.args.get("BypassSandbox");
        self.name == "run_command" && !matches!(said, None | Some(Value::Null | Value::Bool(false)))
    }

    /// The subagent that makes it; none for one of the conversation's own.
    pub(crate) fn subagent(&self) -> Option<&str> {
        self.id.split_once(':').map(|(subagent, _)| subagent)
    }

    pub(crate) fn bytes(&self) -> usize {
        use crate::conversation::memory::value_bytes;
        self.id.len()
            + self.name.len()
            + self.title.len()
            + value_bytes(&self.args)
            + value_bytes(&self.output)
            + value_bytes(&self.content)
            + self.written.as_ref().map_or(0, Written::bytes)
            + self.short.as_ref().map_or(0, |short| short.bytes())
            + 192
    }
}
