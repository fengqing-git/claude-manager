//! Sub-sessions as the daemon checks and words them (the app's `subSession/` rules, moved here).
//! What Claude asks for comes from the model through the guest, so it is checked again and
//! bounded; what the daemon writes into a conversation on another's behalf is an ordinary
//! message: it never opens with what the CLI's box acts on (a slash command, `!`, `#`), and its
//! `@` mentions are quieted so they attach no file.

use std::time::Duration;

use cm_chat::translate::{MAX_SUB_SESSION_TASK_CHARS, title_line};
use cm_chat_proto::REPORT_HEAD;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Sub-sessions one conversation may have open at once, on automatic.
pub(crate) const MAX_CHILDREN: usize = 8;
/// How deep sub-sessions of sub-sessions may go, the top conversation counted.
pub(crate) const MAX_DEPTH: usize = 6;
/// Sub-sessions one account may have open at once, however they nest, on automatic.
pub(crate) const MAX_ACCOUNT_SUB_SESSIONS: usize = 12;
/// Starts Claude may ask for in one account within [`START_WINDOW`], carded or not.
pub(crate) const MAX_STARTS: usize = 8;
pub(crate) const START_WINDOW: Duration = Duration::from_secs(10 * 60);

const MAX_FOLDER_CHARS: usize = 4096;
pub(crate) const MAX_ID_CHARS: usize = 64;
/// Sub-sessions one switch may name; without names it is for all that are open.
const MAX_NAMED: usize = 64;
const MAX_MODEL_CHARS: usize = 100;
/// A reply shorter than this goes whole; a longer one as its start and its end.
const EXCERPT_CHARS: usize = 1000;
const EXCERPT_HEAD: usize = 300;
const EXCERPT_TAIL: usize = 600;

/// How far an account's sub-sessions may go; open counts take ended ones in too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Caps {
    /// Open in one conversation.
    pub(crate) children: usize,
    /// Open in the account, however they nest.
    pub(crate) account: usize,
    /// Asked for in the account within [`START_WINDOW`].
    pub(crate) starts: usize,
}

/// The caps for an account's 「同時進行的任務」 setting: automatic keeps the defaults; a number
/// caps what is open at it, and lets starts come at least that fast.
pub(crate) fn caps(limit: Option<u32>) -> Caps {
    match limit {
        None => Caps {
            children: MAX_CHILDREN,
            account: MAX_ACCOUNT_SUB_SESSIONS,
            starts: MAX_STARTS,
        },
        Some(limit) => {
            let limit = usize::try_from(limit).unwrap_or(usize::MAX);
            Caps {
                children: limit,
                account: limit,
                starts: limit.max(MAX_STARTS),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartRequest {
    pub(crate) title: String,
    /// The task, as Claude wrote it.
    pub(crate) prompt: String,
    /// What the new conversation needs to know besides, since it sees nothing of this one.
    pub(crate) context: String,
    pub(crate) is_worktree: bool,
    /// Absolute Linux path; none for the parent's own folder.
    pub(crate) folder: Option<String>,
    /// Claude says the person asked for it. Only its word: it starts without a card only where
    /// the person's own message allows it (`consent.rs`).
    pub(crate) is_asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MessageRequest {
    pub(crate) session: String,
    pub(crate) message: String,
}

/// Another model, effort or both for sub-sessions that are open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SwitchRequest {
    /// The ids Claude knows them by, each once; none for all of them.
    pub(crate) sessions: Vec<String>,
    /// As Claude named it: a name of the model menu's, for the rules to find there.
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    /// Claude says the person asked for it, which counts only in a turn their own message began.
    pub(crate) is_asked: bool,
}

fn task_text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    (!text.trim().is_empty() && text.chars().count() <= MAX_SUB_SESSION_TASK_CHARS)
        .then(|| text.to_owned())
}

fn is_linux_folder(value: &str) -> bool {
    value.starts_with('/')
        && value.chars().count() <= MAX_FOLDER_CHARS
        && !value
            .chars()
            .any(|char| char <= '\u{1f}' || char == '\u{7f}')
        && !value.split('/').any(|part| part == "..")
}

/// What the plugin put to the daemon, checked again; none for anything out of bounds.
pub(crate) fn parse_start(input: Option<&Value>) -> Option<StartRequest> {
    let input = input?.as_object()?;
    let title = title_line(input.get("title")?.as_str()?)?;
    let prompt = task_text(input.get("prompt"))?;
    let context = match input.get("context") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(context)) if context.chars().count() <= MAX_SUB_SESSION_TASK_CHARS => {
            context.clone()
        }
        Some(_) => return None,
    };
    let folder = match input.get("folder") {
        None | Some(Value::Null) => None,
        Some(Value::String(folder)) if is_linux_folder(folder) => Some(folder.clone()),
        Some(_) => return None,
    };
    Some(StartRequest {
        title,
        prompt,
        context,
        is_worktree: input.get("worktree") == Some(&Value::Bool(true)),
        folder,
        is_asked: input.get("isAsked") == Some(&Value::Bool(true)),
    })
}

fn is_id(session: &str) -> bool {
    session.chars().count() <= MAX_ID_CHARS
        && !session.is_empty()
        && session
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || char == '_' || char == '-')
}

pub(crate) fn parse_message(input: Option<&Value>) -> Option<MessageRequest> {
    let input = input?.as_object()?;
    let session = input.get("session")?.as_str()?;
    let message = task_text(input.get("message"))?;
    is_id(session).then(|| MessageRequest {
        session: session.to_owned(),
        message,
    })
}

/// None for anything out of bounds, and for a switch of neither the model nor the effort.
pub(crate) fn parse_switch(input: Option<&Value>) -> Option<SwitchRequest> {
    let input = input?.as_object()?;
    let word = |key: &str| match input.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(word)) if word.chars().count() <= MAX_MODEL_CHARS => {
            let word = word.trim();
            let is_plain = !word.chars().any(char::is_control);
            is_plain.then(|| (!word.is_empty()).then(|| word.to_owned()))
        }
        Some(_) => None,
    };
    let (model, effort) = (word("model")?, word("effort")?);
    if model.is_none() && effort.is_none() {
        return None;
    }
    let mut sessions: Vec<String> = Vec::new();
    match input.get("sessions") {
        None | Some(Value::Null) => {}
        Some(Value::Array(named)) if (1..=MAX_NAMED).contains(&named.len()) => {
            for session in named {
                let session = session.as_str().filter(|session| is_id(session))?;
                if !sessions.iter().any(|named| named == session) {
                    sessions.push(session.to_owned());
                }
            }
        }
        Some(_) => return None,
    }
    Some(SwitchRequest {
        sessions,
        model,
        effort,
        is_asked: input.get("isAsked") == Some(&Value::Bool(true)),
    })
}

/// `@` would attach a file where the box takes the text: a full-width one reads the same.
pub(crate) fn inert(text: &str) -> String {
    text.replace('@', "＠")
}

/// A reply as the parent hears of it: whole when short, else its start and its end.
pub(crate) fn excerpt(reply: &str) -> String {
    let text = reply.trim();
    let count = text.chars().count();
    if count <= EXCERPT_CHARS {
        return text.to_owned();
    }
    let head: String = text.chars().take(EXCERPT_HEAD).collect();
    let tail: String = text.chars().skip(count - EXCERPT_TAIL).collect();
    format!("{}\n…\n{}", head.trim_end(), tail.trim_start())
}

fn quoted(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// How a sub-session's turn ended; `Unstarted`: it ended before its task could go in; `Plain`
/// and `PlainUnstarted`: it could no longer run here, after or before its task went in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TurnOutcome {
    Answer,
    Aborted,
    Error,
    Other,
    Unstarted,
    Plain,
    PlainUnstarted,
}

impl TurnOutcome {
    fn words(self) -> &'static str {
        match self {
            Self::Answer => "finished a turn",
            Self::Aborted => "was stopped before it finished",
            Self::Error => "stopped with an error",
            Self::Other => "ended a turn",
            Self::Unstarted => "closed before its task could go in; it did not work on it",
            Self::Plain => {
                "fell back to a plain terminal: its turns are no longer reported here and it \
                 takes no more messages from you; anything waiting for it was dropped. The \
                 person can carry on in it"
            }
            Self::PlainUnstarted => {
                "fell back to a plain terminal before its task could go in; it did not work on \
                 it. The person can open it and give it the task"
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Report {
    /// The id Claude knows the sub-session by: what `send_to_session` names it by.
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) outcome: TurnOutcome,
    pub(crate) reply: String,
    /// How a switch of its model or effort failed that its parent was told waits: said once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) switch: Option<String>,
}

/// One message for every report waiting: each sub-session's last word, quoted.
pub(crate) fn report_message(reports: &[Report]) -> String {
    let mut parts = vec![REPORT_HEAD.to_owned()];
    for report in reports {
        let mut head = format!(
            "\"{}\" (id {}) {}.",
            inert(&report.title),
            report.id,
            report.outcome.words()
        );
        if let Some(switch) = &report.switch {
            head.push_str(" The switch that waited there did not come about: ");
            head.push_str(&inert(switch));
            head.push('.');
        }
        let reply = excerpt(&report.reply);
        parts.push(if reply.is_empty() {
            head
        } else {
            format!("{head} Its last reply:\n{}", quoted(&inert(&reply)))
        });
    }
    parts.join("\n\n")
}

/// A parent's message to one of its sub-sessions, said to be from it.
pub(crate) fn parent_message(parent: &str, message: &str) -> String {
    format!(
        "[Message from the conversation that started this one, \"{}\"]\n\n{}",
        inert(parent),
        inert(message.trim())
    )
}

const RULE: &str = "\n\n---\n\n";
const BACKGROUND_HEAD: &str = "Background from the conversation that started this one:\n\n";
const FOOTER_HEAD: &str = "(Claude Manager: this is a sub-session started from the conversation \"";
const FOOTER_REST: &str = "\". Each time you finish a turn, your last reply is passed back to \
                           that conversation, so end with a short summary of what you did and \
                           found.)";
const NOTES_HEAD: &str = "Shared notes folder for this group of sessions (outside the repo; read \
                          siblings’ notes there, leave hand-over notes or large findings there \
                          instead of pasting them into messages): ";

/// A sub-session's first message, the brief it starts from: as the app read it back into a card
/// (`taskBrief.ts`), so its title goes first and the conversation goes by it.
pub(crate) fn task_message(request: &StartRequest, parent: &str, notes: Option<&str>) -> String {
    let context = request.context.trim();
    let mut text = format!(
        "{}\n\n{}",
        inert(&request.title),
        inert(request.prompt.trim())
    );
    if !context.is_empty() {
        text.push_str(RULE);
        text.push_str(BACKGROUND_HEAD);
        text.push_str(&inert(context));
    }
    text.push_str(RULE);
    text.push_str(FOOTER_HEAD);
    text.push_str(&inert(parent));
    text.push_str(FOOTER_REST);
    if let Some(notes) = notes {
        text.push_str("\n\n");
        text.push_str(NOTES_HEAD);
        text.push_str(notes);
    }
    text
}

/// How a sub-session is doing, in the words `list_sessions` gives the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionStatus {
    Starting,
    Working,
    Waiting,
    Unseen,
    Idle,
    Ended,
    Failed,
}

impl SessionStatus {
    /// It does something, or waits for the person: what is asked of it has to wait.
    pub(crate) fn is_busy(self) -> bool {
        matches!(self, Self::Starting | Self::Working | Self::Waiting)
    }

    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Working => "working",
            Self::Waiting => "waiting for the person",
            Self::Unseen => "finished, not seen yet",
            Self::Idle => "idle",
            Self::Ended => "ended",
            Self::Failed => "failed",
        }
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
