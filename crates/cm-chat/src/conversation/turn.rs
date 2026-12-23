//! Turns: their start, their end with what they changed and took, and the end of the whole
//! conversation, as `endTurn` and `fallBack` in the desktop's `chatModel.ts`.

use cm_chat_proto::Timestamp;
use cm_chat_proto::{
    CardState, ChatEndReason, ChatEventBody, FileChange, ItemBody, ToolState, TurnEndReason,
    TurnTokens, notice,
};
use serde_json::Value;

use super::items::Entry;
use super::limit::params_of;
use super::tasks::{TaskKind, TaskState};
use super::{Conversation, Phase, new_item};
use crate::translate::turn_ended;
use crate::wire::BridgeEvent;

const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];

#[derive(Debug, Clone, Default)]
pub(super) struct Turn {
    pub(super) is_running: bool,
    /// A prompt was handed to the CLI and its turn has not started yet.
    pub(super) is_awaiting: bool,
    /// That prompt came from the queue: the row the CLI reports for it says so.
    pub(super) is_queued_handover: bool,
    pub(super) started_at: Option<Timestamp>,
    /// Output tokens of the turn's finished requests.
    pub(super) tokens: u64,
    pub(super) has_unseen_end: bool,
    /// The last turn ended in an error.
    pub(super) has_failed: bool,
}

pub(super) fn millis_between(from: Timestamp, to: Timestamp) -> u64 {
    u64::try_from(to.as_millisecond() - from.as_millisecond()).unwrap_or(0)
}

fn input_path(input: Option<&Value>) -> Option<String> {
    ["file_path", "notebook_path"].into_iter().find_map(|key| {
        input?
            .get(key)?
            .as_str()
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
    })
}

/// One file's change, merged into what the turn already changed of it.
fn note_change(files: &mut Vec<FileChange>, change: FileChange) {
    match files.iter_mut().find(|file| file.path == change.path) {
        Some(file) => {
            file.added = file.added.saturating_add(change.added);
            file.removed = file.removed.saturating_add(change.removed);
            file.is_created |= change.is_created;
        }
        None => files.push(change),
    }
}

impl Conversation {
    pub(super) fn on_turn_start(&mut self, session: Option<&str>) {
        if let Some(session) = session
            && !self.is_named
        {
            self.chat.session = session.to_ascii_lowercase();
            self.is_named = true;
            self.alias = None;
        }
        self.turn.is_running = true;
        self.menu_gone();
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        self.delivery.unrecorded.turn_started();
        self.turn.started_at = Some(self.now);
        self.turn.tokens = 0;
        self.turn.has_unseen_end = false;
        self.turn.has_failed = false;
        self.desktop_mut().turn_started();
        self.reach_turn_started();
    }

    /// The files this turn's finished edits wrote, its own subagents' included, in order.
    fn turn_files(&self) -> Vec<FileChange> {
        let mut changes = Vec::new();
        for entry in self.items.iter().rev() {
            let call = match &entry.item.body {
                ItemBody::User { .. } | ItemBody::TurnEnd { .. } => break,
                ItemBody::Tool(call) => call,
                _ => continue,
            };
            let agent = self
                .tasks
                .list()
                .iter()
                .find(|task| task.kind == TaskKind::Agent && task.id == call.call);
            for step in agent.into_iter().flat_map(|task| task.steps.iter().rev()) {
                let path = input_path(Some(&step.input));
                if EDIT_TOOLS.contains(&step.tool.as_str()) && step.state == ToolState::Done {
                    changes.extend(path.map(|path| FileChange {
                        path,
                        added: 0,
                        removed: 0,
                        is_created: false,
                    }));
                }
            }
            if !EDIT_TOOLS.contains(&call.name.as_str()) || call.state != ToolState::Done {
                continue;
            }
            let change = call.file_change.clone().or_else(|| {
                input_path(call.input.as_ref()).map(|path| FileChange {
                    path,
                    added: 0,
                    removed: 0,
                    is_created: false,
                })
            });
            changes.extend(change);
        }
        let mut files = Vec::new();
        for change in changes.into_iter().rev() {
            note_change(&mut files, change);
        }
        files
    }

    /// Settles what is still open: running calls become `calls`, waiting cards `cards`.
    fn settle_open_items(&mut self, calls: ToolState, cards: &CardState) {
        let open: Vec<String> = self
            .items
            .iter()
            .filter(|entry| match &entry.item.body {
                ItemBody::Tool(call) => call.state == ToolState::Running,
                ItemBody::Card(_) => entry.is_waiting_card(),
                _ => false,
            })
            .map(|entry| entry.item.id.clone())
            .collect();
        let now = self.now;
        for id in open {
            self.change_item(&id, |entry| match &mut entry.item.body {
                ItemBody::Tool(call) => {
                    call.state = calls;
                    call.ended_at = Some(now);
                }
                ItemBody::Card(card) => card.state = cards.clone(),
                _ => {}
            });
        }
    }

    /// Whether it was stopped.
    pub(super) fn end_turn(&mut self, event: &BridgeEvent) -> bool {
        let Some(ending) = turn_ended(event) else {
            return false;
        };
        self.close_block();
        let files = self.turn_files();
        let ran_for = self
            .turn
            .started_at
            .map(|started| u32::try_from(millis_between(started, self.now)).unwrap_or(u32::MAX));
        let counted = (self.turn.tokens > 0).then_some(TurnTokens {
            input: 0,
            output: self.turn.tokens,
            cache_read: 0,
            cache_write: 0,
        });
        let is_stopped = ending.reason == TurnEndReason::Stopped;
        let foreground = if is_stopped {
            TaskState::Stopped
        } else {
            TaskState::Failed
        };
        let now = self.now;
        self.tasks_mut().settle_foreground(foreground, now);
        self.turn.is_running = false;
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        self.turn.started_at = None;
        self.settle_open_items(ending.open_calls, &ending.open_cards);
        let limit = (ending.reason == TurnEndReason::Error)
            .then(|| self.limit_in(event))
            .flatten();
        if let Some(mut body) = ending.notice {
            if let ItemBody::Notice { code, params } = &mut body {
                let tasks = self.tasks.running_count();
                if is_stopped && self.reach.is_interrupting() {
                    notice::TURN_STOPPED_FOR_PERSON.clone_into(code);
                } else if is_stopped && tasks > 0 {
                    params.insert(notice::TASKS.to_owned(), tasks.to_string());
                }
                params.extend(limit.iter().flat_map(params_of));
            }
            let id = self.next_item_id("notice");
            self.add_item(Entry::new(new_item(id, body)));
        }
        let end = match ending.end {
            ItemBody::TurnEnd {
                reason,
                duration_ms,
                tokens,
                cost_usd,
                ..
            } => ItemBody::TurnEnd {
                reason,
                files,
                duration_ms: duration_ms.or(ran_for),
                tokens: tokens.or(counted),
                cost_usd,
            },
            other => other,
        };
        let id = self.next_item_id("summary");
        self.add_item(Entry::new(new_item(id, end)));
        self.turn.has_unseen_end = true;
        self.turn.has_failed = ending.reason == TurnEndReason::Error;
        self.follow_limit(ending.reason, limit);
        self.check_plan_follow();
        self.ultracode_turn_ended();
        is_stopped
    }

    /// The conversation can no longer be followed: what was open is settled, cards as `cards`.
    pub(super) fn fall_back(&mut self, reason: ChatEndReason, cards: CardState) {
        if self.is_ended() {
            return;
        }
        self.close_block();
        self.settle_open_items(ToolState::Error, &cards);
        let now = self.now;
        self.tasks_mut().settle_all(now);
        self.turn = super::turn::Turn {
            has_failed: self.turn.has_failed,
            ..Turn::default()
        };
        self.set_attention(None);
        self.end_desktop_switches();
        self.relaunch = None;
        self.is_dialog_waiting = false;
        self.forget_menu();
        self.abandon_delivery();
        self.abandon_reach();
        self.controls.end_switches();
        self.wanted.ask_again();
        self.plan_follow = None;
        self.timers.cancel_all();
        self.phase = Phase::Ended(reason);
        // The end is the log's last word: how the conversation stands comes before it.
        self.refresh();
        self.emit(ChatEventBody::Ended { reason });
    }

    pub(super) fn ready_timed_out(&mut self) {
        if self.phase == Phase::Starting {
            self.fall_back(
                ChatEndReason::Failed,
                CardState::InTerminal { is_expired: false },
            );
            self.request(super::Request::CloseBridge);
        }
    }
}
