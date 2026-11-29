//! The helper's stdin while it works. Plain text goes in whole and closes. Claude Code reading
//! stream-json keeps it open: messages the user sends meanwhile are written as they come (a
//! writer of its own, so a helper slow to read never holds up its output), are `sent` once
//! written and `delivered` once Claude Code says it took them (`--replay-user-messages`). The
//! user's messages a run starts with travel in its first message and are delivered the same way.
//! Input closes when a turn ends with nothing more on its way, and then the program ends.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::Bytes;
use cm_proto::TeamDeliveryState;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::Team;
use super::linux::Process;
use super::live::feed::{self, Feed};
use super::live::steer::Steer;
use super::runner::Task;
use crate::runtime::SessionInput;

/// How long after a turn ends input stays open for a message Claude Code has not taken yet.
const LINGER: Duration = Duration::from_secs(120);

enum Write {
    /// `ids` are the user's messages the line carries.
    Message {
        ids: Vec<String>,
        line: Bytes,
    },
    End,
}

pub(super) enum Heard {
    Steer(Steer),
    Written { ids: Vec<String>, is_written: bool },
}

/// A line written and not yet taken, with its words: Claude Code's acknowledgement repeats them.
struct Awaiting {
    ids: Vec<String>,
    words: String,
    /// The run's own first message, which carries the user's messages it started with.
    is_first: bool,
}

pub(super) struct Input {
    writer: Option<mpsc::UnboundedSender<Write>>,
    written: mpsc::UnboundedReceiver<(Vec<String>, bool)>,
    steering: Option<mpsc::Receiver<Steer>>,
    /// Messages that waited for the program to start.
    early: VecDeque<Steer>,
    /// The user's messages written and not yet taken, in order.
    awaiting: VecDeque<Awaiting>,
    /// Input closes when this passes with messages still not taken.
    pub(super) linger_at: Option<Instant>,
}

impl Input {
    /// Writes the first message; Claude Code's input stays open for the user's messages.
    pub(super) fn start(team: &Team, id: &str, process: &Process, feed: Feed) -> Self {
        let (writer, mut writes) = mpsc::unbounded_channel::<Write>();
        let (told, written) = mpsc::unbounded_channel();
        let input = process.input.clone();
        tokio::spawn(async move {
            while let Some(write) = writes.recv().await {
                match write {
                    Write::Message { ids, line } => {
                        let is_written = input.send(SessionInput::Data(line)).await.is_ok();
                        if !ids.is_empty() {
                            let _ = told.send((ids, is_written));
                        }
                    }
                    Write::End => {
                        let _ = input.send(SessionInput::Eof).await;
                        return;
                    }
                }
            }
        });
        let mut this = Self {
            writer: Some(writer),
            written,
            steering: None,
            early: VecDeque::new(),
            awaiting: VecDeque::new(),
            linger_at: None,
        };
        match feed {
            Feed::Text(text) => {
                this.send(Write::Message {
                    ids: Vec::new(),
                    line: Bytes::from(text),
                });
                this.send(Write::End);
                this.writer = None;
                // A program reading plain text has it all once it is written.
                team.carried_delivered(id);
            }
            Feed::Live { line, words } => {
                let carried = team.take_carried(id);
                this.send(Write::Message {
                    ids: carried.clone(),
                    line: Bytes::from(line),
                });
                if !carried.is_empty() {
                    this.awaiting.push_back(Awaiting {
                        ids: carried,
                        words,
                        is_first: true,
                    });
                }
                let (receiver, waiting) = team.open_steering(id);
                this.steering = Some(receiver);
                // Written first, in order, before anything new.
                this.early.extend(waiting);
            }
        }
        this
    }

    fn send(&self, write: Write) {
        if let Some(writer) = &self.writer {
            let _ = writer.send(write);
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.writer.is_some()
    }

    /// What happened to the input next: a message to write, or one written.
    pub(super) async fn next(&mut self) -> Option<Heard> {
        if let Some(steer) = self.early.pop_front() {
            return Some(Heard::Steer(steer));
        }
        let steering = self.steering.as_mut();
        tokio::select! {
            steer = async {
                match steering {
                    Some(receiver) => receiver.recv().await,
                    None => std::future::pending().await,
                }
            } => steer.map(Heard::Steer),
            written = self.written.recv() => written.map(|(ids, is_written)| Heard::Written { ids, is_written }),
        }
    }

    /// Writes the user's message as Claude Code reads it.
    pub(super) async fn write(&mut self, team: &Team, id: &str, task: &Task, steer: Steer) {
        if !self.is_open() {
            team.queue_again(id, steer);
            return;
        }
        let (line, words) = feed::claude_line(task, &steer.id, &steer.text, &steer.images).await;
        self.send(Write::Message {
            ids: vec![steer.id.clone()],
            line: Bytes::from(line),
        });
        self.awaiting.push_back(Awaiting {
            ids: vec![steer.id],
            words,
            is_first: false,
        });
        self.linger_at = None;
    }

    pub(super) fn written(&mut self, team: &Team, id: &str, messages: &[String], is_written: bool) {
        if is_written {
            for message in messages {
                team.tell_delivery(id, message, TeamDeliveryState::Sent, None);
            }
            return;
        }
        self.awaiting
            .retain(|waiting| !waiting.ids.iter().any(|held| messages.contains(held)));
        for message in messages {
            team.tell_delivery(
                id,
                message,
                TeamDeliveryState::Failed,
                Some("the helper's program ended before it got the message".into()),
            );
        }
    }

    /// Claude Code took a message: the first one written with these words, otherwise the run's
    /// own first message, which it always takes first.
    pub(super) fn took(&mut self, team: &Team, id: &str, words: &str) {
        let at = self
            .awaiting
            .iter()
            .position(|waiting| waiting.words == words)
            .or_else(|| self.awaiting.iter().position(|waiting| waiting.is_first));
        if let Some(taken) = at.and_then(|at| self.awaiting.remove(at)) {
            deliver(team, id, &taken.ids);
        }
        self.linger_at = None;
    }

    /// A turn ended: the run's first message was read whatever Claude Code repeated, and input
    /// closes unless a message is still on its way.
    pub(super) fn turn_ended(&mut self, team: &Team, id: &str) {
        if let Some(at) = self.awaiting.iter().position(|waiting| waiting.is_first)
            && let Some(first) = self.awaiting.remove(at)
        {
            deliver(team, id, &first.ids);
        }
        if !self.is_open() {
            return;
        }
        let has_unread =
            self.early.len() + self.steering.as_ref().map_or(0, |receiver| receiver.len()) > 0;
        if has_unread {
            return;
        }
        if self.awaiting.is_empty() {
            self.close(team, id);
        } else {
            self.linger_at = Some(Instant::now() + LINGER);
        }
    }

    /// No more input: messages not written yet wait for the next run.
    pub(super) fn close(&mut self, team: &Team, id: &str) {
        if let Some(mut receiver) = self.steering.take() {
            team.close_steering(id, &mut receiver);
        }
        for steer in self.early.drain(..) {
            team.queue_again(id, steer);
        }
        self.send(Write::End);
        self.writer = None;
        self.linger_at = None;
    }

    /// The program ended. Messages written and not taken were read when it ended on its own
    /// after its input closed; otherwise they never were.
    pub(super) fn end(&mut self, team: &Team, id: &str, is_clean: bool) {
        let was_open = self.is_open();
        self.close(team, id);
        for waiting in self.awaiting.drain(..) {
            for message in &waiting.ids {
                if is_clean && !was_open {
                    team.tell_delivery(id, message, TeamDeliveryState::Delivered, None);
                } else {
                    team.tell_delivery(
                        id,
                        message,
                        TeamDeliveryState::Failed,
                        Some("the helper stopped before it read the message; send it again".into()),
                    );
                }
            }
        }
    }
}

fn deliver(team: &Team, id: &str, messages: &[String]) {
    for message in messages {
        team.tell_delivery(id, message, TeamDeliveryState::Delivered, None);
    }
}
