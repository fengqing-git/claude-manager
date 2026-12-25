//! The plugin's events, as `applyEvent` in the desktop's `chatModel.ts` takes them: messages,
//! commands' output, notices, and what only the desktop shows.

use std::collections::BTreeMap;

use cm_chat_proto::limits::{MAX_TOOL_OUTPUT_BYTES, cut_bytes, cut_chars};
use cm_chat_proto::{ItemBody, notice};

use super::items::Entry;
use super::text::BlockKind;
use super::typing::is_unseen;
use super::{Attention, Conversation, new_item};
use crate::translate::{block_item_id, notice_of};
use crate::wire::BridgeEvent;

/// Notices that say a hand-over reached no turn.
const ENDS_HANDOVER: [&str; 3] = [
    notice::SUBMIT_FAILED,
    notice::SUBMIT_BLOCKED,
    notice::IMAGE_FAILED,
];
const MAX_REF_KEY_CHARS: usize = 120;

/// `text` as it is told from others: without image markers and what nobody sees, which the CLI adds
/// and takes out, white space as single spaces.
pub(super) fn plain_words(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("[Image #") {
        let after = &rest[start + "[Image #".len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(']') {
            kept.push_str(&rest[..start]);
            rest = &after[digits + 1..];
        } else {
            kept.push_str(&rest[..start + 1]);
            rest = &rest[start + 1..];
        }
    }
    kept.push_str(rest);
    kept.retain(|c| !is_unseen(c));
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A message's words to match it by.
pub(super) fn prompt_key(text: &str) -> String {
    cut_chars(&plain_words(text), MAX_REF_KEY_CHARS).to_owned()
}

/// Where a prompt of the person's comes from, typed here or in the terminal, as the plugin names
/// it (`isPersonRow`): not a scheduled wake-up, a delivery or another session's message.
pub const PERSON_ORIGINS: [&str; 3] = ["composer", "bridge", "plugin_user"];

fn is_persons(origin: &str) -> bool {
    PERSON_ORIGINS.contains(&origin)
}

impl Conversation {
    pub(super) fn add_notice(&mut self, code: &str, detail: &str) {
        let key = if code == notice::EVENTS_LOST {
            notice::LOST
        } else {
            notice::DETAIL
        };
        if ENDS_HANDOVER.contains(&code) {
            self.turn.is_awaiting = false;
            self.turn.is_queued_handover = false;
        }
        if code == notice::SUBMIT_FAILED {
            self.delivery.unrecorded.all_lost();
            self.forget_entered();
        }
        let params = if detail.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([(key.to_owned(), detail.to_owned())])
        };
        let id = self.next_item_id("notice");
        let body = ItemBody::Notice {
            code: code.to_owned(),
            params,
        };
        self.add_item(Entry::new(new_item(id, body)));
    }

    fn on_user(&mut self, text: &str, origin: &str, images: u32) {
        if is_persons(origin) {
            self.entered_by_person(text);
            for key in self.prompt_was_told(text) {
                self.keys.unstarted(&key, false);
            }
        } else {
            self.enter_was_told(text, false);
        }
        let count = (images as usize).min(self.delivery.sent_images.len());
        let images: Vec<_> = self.delivery.sent_images.drain(..count).collect();
        self.desktop_mut().suggestion = None;
        if self.holds_row(text, &images) {
            return;
        }
        let from_queue = self.turn.is_queued_handover;
        self.turn.is_queued_handover = false;
        self.add_user(text, images, from_queue, !is_persons(origin));
    }

    /// Gives the oldest message still waiting for its id in the session file the one it now
    /// has, and tells the viewers. Messages reach the file in the order they were sent; the
    /// words must agree too. Whether one has it.
    fn attach_reference(&mut self, reference: &str, text: &str) -> bool {
        if self
            .items
            .iter()
            .any(|entry| entry.reference.as_deref() == Some(reference))
        {
            return true;
        }
        let key = prompt_key(text);
        let found = self.items.iter().find(|entry| {
            entry.reference.is_none()
                && match (&entry.prompt, &entry.item.body) {
                    (Some(prompt), _) => prompt.starts_with(&key),
                    (None, ItemBody::User { text, .. }) => prompt_key(text).starts_with(&key),
                    _ => false,
                }
        });
        let Some(id) = found.map(|entry| entry.item.id.clone()) else {
            return false;
        };
        self.change_item(&id, |entry| {
            entry.reference = Some(reference.to_owned());
            entry.prompt = None;
            if let ItemBody::User {
                reference: shown, ..
            } = &mut entry.item.body
            {
                *shown = Some(reference.to_owned());
            }
        });
        true
    }

    fn on_command_output(&mut self, name: &str, args: &str, text: &str) {
        if name == "clear" {
            self.begin_successor();
            return;
        }
        if name == "effort" {
            let args = args.trim();
            let lower = args.to_ascii_lowercase();
            let is_ultracode = lower.strip_prefix("ultracode").is_some_and(|rest| {
                !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            });
            if !args.is_empty() && !is_ultracode {
                self.add_command(name, text);
                return;
            }
            // The `/effort` a switch runs is reported by the switch, not as typed.
            if self.desktop.ultracode_unanswered > 0 {
                return;
            }
            let way = lower.strip_prefix("ultracode").and_then(|rest| {
                let word = rest.strip_prefix(char::is_whitespace)?.trim_start();
                let word: String = word
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                match word.as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => None,
                }
            });
            self.desktop_mut()
                .hear_ultracode(way.filter(|_| is_ultracode), "");
            self.ultracode_replied();
        }
        self.add_command(name, text);
        if name == "compact" {
            // One that was stopped or failed says no more than this.
            self.compaction_told_over();
        }
    }

    fn add_command(&mut self, name: &str, text: &str) {
        self.delivery.command_ran(name);
        let id = self.next_item_id("command");
        let body = ItemBody::Command {
            name: name.to_owned(),
            text: cut_bytes(text, MAX_TOOL_OUTPUT_BYTES * 4).to_owned(),
        };
        self.add_item(Entry::new(new_item(id, body)));
    }

    pub(super) fn on_event(&mut self, event: &BridgeEvent) {
        match event {
            BridgeEvent::User {
                text,
                origin,
                images,
            } => self.on_user(text, origin, *images),
            BridgeEvent::TurnStart { turn, session } => {
                self.on_turn_start(turn, session.as_deref());
            }
            BridgeEvent::Text { text, .. } | BridgeEvent::Thinking { text, .. } => {
                let kind = if matches!(event, BridgeEvent::Text { .. }) {
                    BlockKind::Text
                } else {
                    BlockKind::Thinking
                };
                if let Some(id) = block_item_id(event) {
                    self.reach_output();
                    self.stream(kind, id, text);
                }
            }
            BridgeEvent::Tokens { output } => {
                // Saturating float-to-int casts are the intent: the wire checked it is not negative.
                self.turn.tokens = self.turn.tokens.saturating_add(*output as u64);
                self.desktop_mut().stream_chars = 0;
            }
            BridgeEvent::Step { model, effort } => {
                self.reach_step();
                self.controls.model = Some(model.clone());
                self.controls.effort = effort.clone();
            }
            BridgeEvent::Model {
                request_id,
                model,
                text,
                is_cache_warm,
                is_auto,
            } => self.on_model(
                request_id.as_deref(),
                model.as_deref(),
                text,
                *is_cache_warm,
                *is_auto,
            ),
            BridgeEvent::Effort {
                request_id,
                level,
                text,
            } => self.on_effort(request_id.as_deref(), level.as_deref(), text),
            BridgeEvent::Models { options } => self.controls.model_options = options.clone(),
            BridgeEvent::ToolStart { agent, .. } => {
                if agent.is_none() {
                    self.reach_output();
                }
                self.on_tool_start(event);
            }
            BridgeEvent::ToolEnd { .. } => self.on_tool_end(event),
            BridgeEvent::UserRef { reference, text } => {
                let is_shown = self.attach_reference(reference, text);
                self.reach.reference = (!is_shown).then(|| (reference.clone(), text.clone()));
            }
            BridgeEvent::UserRead { text } => {
                if self.reach.reference.is_some() {
                    // Of a prompt nothing was told of before.
                    self.entered_by_person(text);
                }
                self.enter_was_told(text, false);
                self.delivery.was_read(text);
                self.reach_read(text);
                if let Some((reference, beginning)) = self.reach.reference.take() {
                    self.attach_reference(&reference, &beginning);
                }
                self.delivery.unrecorded.recorded(text);
            }
            BridgeEvent::Compact { is_on } => self.on_compact(*is_on),
            BridgeEvent::CommandOutput { name, args, text } => {
                self.on_command_output(name, args, text);
            }
            BridgeEvent::TurnEnd { is_cut, .. } => {
                let is_stopped = if *is_cut {
                    self.turn_cut_short(event);
                    false
                } else {
                    self.end_turn(event)
                };
                self.wait_for_entered();
                self.reach_turn_ended(is_stopped);
                self.rest_before_switch();
                // Whatever way a turn ends, what waits goes next, unless a limit keeps it.
                self.pump();
            }
            BridgeEvent::PermissionSettled {
                id,
                outcome,
                reason,
            } => self.on_permission_settled(id, *outcome, reason),
            BridgeEvent::Attention {
                reason,
                message,
                skipped,
            } => {
                // The dialog a card that expired moved to is the one the plugin now tells of.
                if !self.attention.as_ref().is_some_and(|told| told.is_expired) {
                    self.set_attention(Some(Attention {
                        reason: *reason,
                        message: message.clone(),
                        is_expired: false,
                    }));
                }
                if *skipped {
                    self.desktop_mut().org.has_skipped_prompt = true;
                }
            }
            BridgeEvent::Notice { .. } => {
                if let Some(ItemBody::Notice { code, params }) = notice_of(event) {
                    let detail = params.get(notice::DETAIL).cloned().unwrap_or_default();
                    self.add_notice(&code, &detail);
                }
            }
            BridgeEvent::Gap { lost } => {
                // An answer may be among what was lost, and so may the start of a turn or the end
                // of a compaction.
                self.desktop_mut().ultracode_unanswered = 0;
                self.turn.is_awaiting = false;
                self.turn.is_queued_handover = false;
                self.delivery.unrecorded.all_lost();
                self.doubt_entered();
                self.add_notice(notice::EVENTS_LOST, &lost.to_string());
                self.compaction_told_over();
            }
            BridgeEvent::PromptFilled {
                request_id,
                is_filled,
                refusal,
            } => self.on_prompt_filled(request_id, *is_filled, *refusal),
            _ => self.on_desktop_event(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{Config, Input};
    use cm_chat_proto::Timestamp;
    use cm_chat_proto::{ChatRef, PermissionModeId};
    use serde_json::json;

    fn conversation() -> Conversation {
        let config = Config {
            chat: ChatRef {
                instance: "11111111-2222-4333-8444-555555555555"
                    .parse()
                    .expect("an instance"),
                session: "33333333-2222-4333-8444-555555555555".to_owned(),
            },
            epoch: "e".to_owned(),
            cwd: "/w".to_owned(),
            title: String::new(),
            mode: Some(PermissionModeId::Default),
            model: None,
            effort: None,
            is_resumed: true,
            is_fork: false,
            request_prefix: String::new(),
            person: Default::default(),
            models: Vec::new(),
        };
        Conversation::new(Timestamp::UNIX_EPOCH, config).0
    }

    fn play(conversation: &mut Conversation, events: &[serde_json::Value]) {
        for raw in events {
            let line = conversation.last_line + 1;
            let text = json!({ "type": "event", "event": raw }).to_string();
            let input = Input::bridge_line(line, &text).expect("a sound line");
            conversation.handle(Timestamp::UNIX_EPOCH, input);
        }
    }

    fn effort_report(args: &str) -> serde_json::Value {
        json!({ "kind": "command_output", "name": "effort", "args": args, "text": "" })
    }

    #[test]
    fn hides_the_effort_report_a_switch_ran_even_after_that_switch_gave_up() {
        for args in ["ultracode on", "ultracode off", ""] {
            let mut asked = conversation();
            asked.desktop.ultracode_unanswered = 1;
            play(&mut asked, &[effort_report(args)]);
            assert_eq!(asked.items.len(), 0, "{args}");
            assert_eq!(asked.desktop.ultracode_reply, None);
        }
        let mut other = conversation();
        other.desktop.ultracode_unanswered = 1;
        play(&mut other, &[effort_report("high")]);
        assert_eq!(
            (other.items.len(), other.desktop.ultracode_reply.is_none()),
            (1, true)
        );
    }

    #[test]
    fn counts_down_what_the_cli_has_yet_to_answer_and_not_below_nothing() {
        let answer = json!({ "kind": "ultracode", "isOn": true, "text": "" });
        let mut asked = conversation();
        asked.desktop.ultracode_unanswered = 2;
        play(&mut asked, std::slice::from_ref(&answer));
        assert_eq!(asked.desktop.ultracode_unanswered, 1);
        play(&mut asked, &[answer.clone(), answer]);
        assert_eq!(asked.desktop.ultracode_unanswered, 0);
    }

    #[test]
    fn stops_counting_on_answers_once_events_are_lost() {
        let mut asked = conversation();
        asked.desktop.ultracode_unanswered = 1;
        play(&mut asked, &[json!({ "kind": "gap", "lost": 3 })]);
        assert_eq!(asked.desktop.ultracode_unanswered, 0);
    }

    #[test]
    fn tells_a_reply_a_switch_was_waiting_for_from_one_it_was_not() {
        let answer = json!({ "kind": "ultracode", "isOn": true, "text": "" });
        let mut idle = conversation();
        play(&mut idle, std::slice::from_ref(&answer));
        assert_eq!(
            idle.desktop.ultracode_reply.map(|reply| reply.is_awaited),
            Some(false)
        );
        let mut switching = conversation();
        switching.desktop.is_switching_ultracode = true;
        play(&mut switching, &[answer]);
        assert_eq!(
            switching
                .desktop
                .ultracode_reply
                .map(|reply| reply.is_awaited),
            Some(true)
        );
    }

    #[test]
    fn ends_a_hand_over_only_with_a_notice_that_says_it_reached_no_turn() {
        for (code, is_awaiting) in [(notice::IMAGE_FAILED, false), (notice::TURN_ERROR, true)] {
            let mut handed = conversation();
            handed.turn.is_awaiting = true;
            handed.turn.is_queued_handover = true;
            handed.add_notice(code, "");
            assert_eq!(
                (handed.turn.is_awaiting, handed.turn.is_queued_handover),
                (is_awaiting, is_awaiting),
                "{code}"
            );
        }
    }

    #[test]
    fn matches_messages_by_their_words_alone() {
        assert_eq!(prompt_key("second [Image #1] look"), "second look");
        assert_eq!(prompt_key("second   look"), "second look");
        assert_eq!(
            prompt_key("\u{feff}se\u{200b}cond \u{200e}look"),
            "second look"
        );
        assert_eq!(prompt_key(&"x".repeat(300)).len(), MAX_REF_KEY_CHARS);
    }
}
