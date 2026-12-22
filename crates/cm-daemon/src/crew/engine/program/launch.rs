//! How a worker's program is started for a turn, over the drivers of `team::agents`: its
//! arguments, what goes in first, and the pictures of the messages it reads.

use std::path::Path;

use cm_platform::without_verbatim_prefix;
use cm_proto::HostAgentKind;
use tempfile::TempPath;

use super::super::frame;
use super::super::host::{self, Host};
use super::super::{End, Message, RunSpec, ends};
use crate::team::agents::Agent;
use crate::team::agents::command::{self, Files, TaskTools, Turn};
use crate::team::live::attach;
use crate::team::live::images::Image;

/// What one turn says to the worker.
pub(super) struct Words {
    pub(super) text: String,
    /// Inside the message, for Claude Code.
    inline: Vec<Image>,
    /// Files the program is given as arguments, for Codex resuming.
    files: Vec<String>,
}

impl Words {
    pub(super) fn plain(text: String) -> Self {
        Self {
            text,
            inline: Vec::new(),
            files: Vec::new(),
        }
    }

    /// A line of Claude Code's stream-json input.
    pub(super) fn claude_line(&self) -> String {
        let inline: Vec<&Image> = self.inline.iter().collect();
        attach::claude_message(&self.text, &inline)
    }
}

/// The messages a turn begins with, as one text, with their pictures where `agent` sees them.
pub(super) async fn words(
    agent: &Agent,
    worktree: &Path,
    has_session: bool,
    messages: &[Message],
) -> Words {
    let mut texts = Vec::new();
    let mut words = Words::plain(String::new());
    for message in messages {
        let images: Vec<Image> = message.images.iter().map(host::image).collect();
        let (inline, files): (Vec<Image>, Vec<Image>) = if agent.kind == HostAgentKind::ClaudeCode {
            images.into_iter().partition(attach::is_inline)
        } else {
            (Vec::new(), images)
        };
        let paths = host::save_images(worktree, &message.id, files).await;
        let text = frame::words(message);
        if agent.kind == HostAgentKind::Codex && has_session {
            words.files.extend(paths);
            texts.push(text);
        } else {
            texts.push(attach::naming_files(&text, &paths));
        }
        words.inline.extend(inline);
    }
    words.text = texts.join("\n\n");
    if agent.kind == HostAgentKind::ClaudeCode {
        words.text = frame::no_command(&words.text);
    }
    words
}

/// What a turn goes on from.
pub(super) enum From<'a> {
    Fresh,
    Session(&'a str),
    /// A program without conversations runs its task again, told what came of it last time.
    Rerun {
        task: &'a str,
        previous: Option<&'a str>,
    },
}

/// How a program is started besides what it says.
pub(super) struct StartWith<'a> {
    /// The run's first turn.
    pub(super) is_first: bool,
    /// The service tier a Codex is asked for.
    pub(super) tier: Option<&'a str>,
}

/// A program ready to be started.
pub(super) struct Ready {
    pub(super) args: Vec<String>,
    /// What goes to its input first.
    pub(super) input: String,
    pub(super) files: Written,
}

/// The files a catalog CLI is given for a turn, removed when dropped.
#[derive(Default)]
pub(super) struct Written {
    /// Its text, when it reads that from a file.
    text: Option<TempPath>,
    /// Its model and effort, when it takes them from one.
    choice: Option<TempPath>,
}

pub(super) async fn prepare(
    host: &Host,
    agent: &Agent,
    spec: &RunSpec,
    words: &Words,
    from: From<'_>,
    start: StartWith<'_>,
) -> Result<Ready, End> {
    let worktree = without_verbatim_prefix(&spec.worktree)
        .display()
        .to_string();
    let is_claude = agent.kind == HostAgentKind::ClaudeCode;
    // What speaks no system prompt hears its instructions again when a run takes it up.
    let text = match &from {
        From::Session(_) if start.is_first && !is_claude => {
            format!("{}\n\n## Message\n\n{}", spec.instructions, words.text)
        }
        _ => words.text.clone(),
    };
    let turn = match from {
        From::Fresh => Turn::Fresh { task: &text },
        From::Session(session) => Turn::Again {
            session: Some(session),
            message: &text,
            task: None,
            previous: None,
            images: &words.files,
        },
        From::Rerun { task, previous } => Turn::Again {
            session: None,
            message: &text,
            task: Some(task),
            previous,
            images: &[],
        },
    };
    let choice = agent.choice(spec.model.as_deref(), spec.effort.as_deref());
    let cm = host.cm();
    let tools = cm.as_deref().map(|cm| TaskTools {
        cm,
        job: &spec.task,
        token: &spec.tools.token,
    });
    let files = match agent.cli {
        Some(cli) => {
            let text = cli
                .is_written()
                .then(|| command::text(agent.kind, &turn, &spec.instructions));
            write(text, cli.patch(choice))
                .await
                .map_err(|error| ends::of_start(&error.to_string()))?
        }
        None => Written::default(),
    };
    let text = files.text.as_deref().map(without_verbatim_prefix);
    let chosen = files.choice.as_deref().map(without_verbatim_prefix);
    let (mut args, input) = command::launch(
        agent,
        choice,
        &turn,
        &spec.instructions,
        &worktree,
        Files {
            text: text.as_deref(),
            choice: chosen.as_deref(),
        },
        tools,
    );
    if agent.kind == HostAgentKind::Codex
        && let Some(tier) = start.tier
    {
        // Options go ahead of `-` and, when it resumes, of the conversation.
        let last = if matches!(
            turn,
            Turn::Again {
                session: Some(_),
                ..
            }
        ) {
            2
        } else {
            1
        };
        let at = args.len().saturating_sub(last);
        args.splice(
            at..at,
            ["-c".to_owned(), format!("service_tier=\"{tier}\"")],
        );
    }
    let input = if is_claude {
        words.claude_line()
    } else if agent.kind == HostAgentKind::Codex && matches!(turn, Turn::Fresh { .. }) {
        frame::from_crew(&input)
    } else {
        input
    };
    Ok(Ready { args, input, files })
}

/// The text and the choice, each in a file of its own that only the user can read.
async fn write(text: Option<String>, choice: Option<String>) -> std::io::Result<Written> {
    fn file(suffix: &str, content: &str) -> std::io::Result<TempPath> {
        let mut file = tempfile::Builder::new()
            .prefix("cm-task-")
            .suffix(suffix)
            .tempfile()?;
        std::io::Write::write_all(&mut file, content.as_bytes())?;
        file.as_file().sync_all()?;
        // The CLI opens it by name: only the path is kept, not an open handle.
        Ok(file.into_temp_path())
    }
    if text.is_none() && choice.is_none() {
        return Ok(Written::default());
    }
    tokio::task::spawn_blocking(move || {
        Ok(Written {
            text: text.map(|text| file(".md", &text)).transpose()?,
            choice: choice.map(|choice| file(".yml", &choice)).transpose()?,
        })
    })
    .await
    .map_err(std::io::Error::other)?
}
