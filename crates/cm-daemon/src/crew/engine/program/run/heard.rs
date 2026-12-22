//! What a program prints, and how its turns and the program itself end.

use cm_proto::{CrewActivityKind, ExitStatus, HostAgentKind, TeamJobItem};
use tokio::time::Instant;

use super::super::super::{End, Message, Output, ends, frame, quota};
use super::super::launch::{self, Words};
use super::super::process::{Heard, Program, status_words};
use super::{LAST_WORD_GRACE, LINE_EVERY, Run};
use crate::team::stream::{Piece, Said};

impl Run<'_> {
    pub(super) async fn heard(&mut self, heard: Heard) -> Option<End> {
        match heard {
            Heard::Stdout(bytes) => {
                if self.quiet.heard() {
                    self.say(Output::Heard).await;
                }
                if !self.is_live() {
                    self.delivered_starting().await;
                }
                let said = self.parser.push(&bytes);
                self.pieces().await;
                for said in said {
                    if let Some(end) = self.said(said).await {
                        return Some(end);
                    }
                }
                self.pause_if_free();
                None
            }
            Heard::Stderr(lines) => {
                if self.quiet.heard() {
                    self.say(Output::Heard).await;
                }
                self.items(lines).await;
                None
            }
            Heard::Ended(status) => self.ended(status).await,
        }
    }

    pub(super) async fn items(&mut self, items: Vec<TeamJobItem>) {
        if !items.is_empty() {
            self.say(Output::Items(items)).await;
        }
    }

    /// The messages a program was started with are read once it says anything; Claude Code says
    /// itself what it took.
    async fn delivered_starting(&mut self) {
        self.began().await;
        for message in std::mem::take(&mut self.starting) {
            self.say(Output::Delivered { id: message.id }).await;
        }
    }

    /// The worker has what the run began with, and the messages in it.
    async fn began(&mut self) {
        self.has_begun = true;
        if let Some(session) = self.untold.take() {
            self.say(Output::Session(session)).await;
        }
        for id in std::mem::take(&mut self.carried) {
            self.say(Output::Delivered { id }).await;
        }
    }

    /// What the output adds to the transcript, in order, with Claude Code taking the messages
    /// written to it.
    async fn pieces(&mut self) {
        let mut items = Vec::new();
        for piece in self.parser.take_pieces() {
            match piece {
                Piece::Item(item) => {
                    if let Some((kind, text)) = self.steps.see(&item) {
                        self.activity(kind, text).await;
                    }
                    items.push(item);
                }
                Piece::Took(words) => {
                    self.items(std::mem::take(&mut items)).await;
                    self.took(&words).await;
                }
            }
        }
        self.items(items).await;
    }

    async fn took(&mut self, words: &str) {
        self.began().await;
        // In the order written; one taken means those before it were too.
        let at = self
            .written
            .iter()
            .position(|written| written.words.trim() == words.trim())
            .unwrap_or(0);
        for written in self
            .written
            .drain(..(at + 1).min(self.written.len()))
            .collect::<Vec<_>>()
        {
            for message in written.messages {
                self.say(Output::Delivered { id: message.id }).await;
            }
        }
    }

    pub(super) async fn announce(&mut self, session: Option<String>, model: Option<String>) {
        if self.is_announced {
            return;
        }
        self.is_announced = true;
        self.say(Output::Started {
            session,
            chat: None,
            host: None,
            model,
        })
        .await;
    }

    async fn said(&mut self, said: Said) -> Option<End> {
        match said {
            Said::Started { session, model } => {
                let is_new = self.session.as_ref() != Some(&session);
                self.first = None;
                self.session = Some(session.clone());
                if !is_new {
                    self.announce(Some(session), model).await;
                    return None;
                }
                self.announce(None, model).await;
                self.untold = Some(session);
                if !self.is_live() || self.has_begun {
                    self.began().await;
                }
                None
            }
            Said::ToolUse { step, .. } => {
                // A program read as plain text has no calls: its latest line is the activity.
                if self.agent.is_rerun()
                    && self
                        .line_said_at
                        .is_none_or(|at| at.elapsed() >= LINE_EVERY)
                {
                    self.line_said_at = Some(Instant::now());
                    self.activity(CrewActivityKind::Tool, Some(step)).await;
                }
                None
            }
            Said::Usage { kind, reading } => {
                self.say(Output::Quota(vec![quota::of_claude(&kind, &reading)]))
                    .await;
                None
            }
            Said::Finished { text, is_error } => self.turn_over(text, is_error).await,
        }
    }

    async fn turn_over(&mut self, text: String, is_error: bool) -> Option<End> {
        let was_interrupted = self.turn.as_ref().is_some_and(|turn| turn.is_interrupted);
        self.interrupt_at = None;
        if was_interrupted {
            return self.interrupted().await;
        }
        if is_error {
            if self.is_tier_refused(&text) {
                return self.without_tier().await;
            }
            return Some(self.failed(&text));
        }
        if let Some(end) = ends::of_answer(&text) {
            return Some(end);
        }
        self.steps.clear();
        if !text.trim().is_empty() {
            self.previous = Some(text.clone());
        }
        self.turn = None;
        self.began().await;
        self.say(Output::TurnEnded {
            text: Some(text).filter(|text| !text.trim().is_empty()),
        })
        .await;
        if !self.written.is_empty() && self.pause_at.is_none() {
            // Claude Code begins the next turn with what it has not taken yet by itself.
            self.turn_began().await;
            return None;
        }
        if self.pause_at.is_some() {
            return Some(End::Paused);
        }
        if !self.is_live()
            && let Some(program) = &mut self.program
        {
            program.expect_end(LAST_WORD_GRACE);
        }
        self.next_turn().await
    }

    /// The turn was cut short as asked.
    async fn interrupted(&mut self) -> Option<End> {
        self.turn = None;
        self.steps.clear();
        self.interrupt_at = None;
        if self.pause_at.is_some() {
            return Some(End::Paused);
        }
        if self.program.is_some() && !self.written.is_empty() {
            // Claude Code goes on by itself with what it has not taken; the rest follows.
            self.turn_began().await;
            for message in std::mem::take(&mut self.waiting) {
                self.write_message(message).await;
            }
            return None;
        }
        self.next_turn().await
    }

    /// The end a turn that failed with `text` leads to. A program read as plain text often says
    /// why on stderr only.
    fn failed(&self, text: &str) -> End {
        let stderr = self.program.as_ref().map(Program::stderr);
        let complaint = self.parser.complaint().unwrap_or_default();
        let said = match text.trim() {
            "" => match complaint.trim() {
                "" => stderr.unwrap_or_default(),
                complaint => complaint.to_owned(),
            },
            text if self.agent.is_rerun() => {
                format!("{}\n{text}", stderr.unwrap_or_default())
            }
            text => text.to_owned(),
        };
        ends::of_turn(&said)
    }

    async fn ended(&mut self, status: Option<ExitStatus>) -> Option<End> {
        let mut program = self.program.take()?;
        self.files = launch::Written::default();
        if let Some(line) = program.rest_of_stderr() {
            self.items(vec![line]).await;
        }
        let said = status.and_then(|status| self.parser.end(status));
        self.pieces().await;
        if self.turn.is_none() {
            // It had given its answer, or sat between turns.
            return self.next_turn().await;
        }
        if self.turn.as_ref().is_some_and(|turn| turn.is_interrupted) {
            // What it was given and did not read goes again.
            let unread = std::mem::take(&mut self.written)
                .into_iter()
                .flat_map(|written| written.messages)
                .chain(std::mem::take(&mut self.starting));
            let unread: Vec<Message> = unread.collect();
            for message in unread.into_iter().rev() {
                self.waiting.push_front(message);
            }
            return self.interrupted().await;
        }
        if let Some(Said::Finished { text, is_error }) = said {
            if is_error {
                let stderr = program.stderr();
                let said = if stderr.trim().is_empty() {
                    text
                } else {
                    stderr
                };
                let has_started = self.has_answered();
                return Some(ends::of_exit(&status_words(status), &said, has_started));
            }
            self.delivered_starting().await;
            return self.turn_over(text, false).await;
        }
        let complaint = self.parser.complaint().unwrap_or_default();
        let said = format!("{complaint}\n{}", program.stderr());
        if self.is_tier_refused(&said) {
            return self.without_tier().await;
        }
        Some(ends::of_exit(
            &status_words(status),
            said.trim(),
            self.session.is_some() && self.is_announced,
        ))
    }

    /// A Codex that was asked for a service tier refused it, not the work.
    fn is_tier_refused(&self, said: &str) -> bool {
        self.agent.kind == HostAgentKind::Codex && self.tier.is_some() && ends::refuses_tier(said)
    }

    /// Starts the turn once more without the service tier that was refused.
    async fn without_tier(&mut self) -> Option<End> {
        if let Some(tier) = self.tier.take() {
            self.items(vec![TeamJobItem::Notice {
                text: frame::without_tier(&tier),
                is_error: false,
            }])
            .await;
        }
        if let Some(program) = self.program.take() {
            program.end().await;
        }
        self.turn = None;
        self.steps.clear();
        let text = match (&self.session, self.asked.take()) {
            // The conversation has the message already.
            (Some(_), _) => frame::AGAIN.to_owned(),
            (None, Some(asked)) => asked,
            (None, None) => frame::CONTINUE.to_owned(),
        };
        let is_fresh = self.session.is_none();
        self.launch(Words::plain(text), is_fresh).await.err()
    }

    /// A program without conversations got going once it said anything.
    fn has_answered(&self) -> bool {
        self.line_said_at.is_some() || self.previous.is_some()
    }
}
