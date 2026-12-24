//! The commands of the turn under way. An interruption ends the turn only: Codex lets its
//! commands go on, so those the model still waited for are ended too. One it went on from, such
//! as a development server, stays.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::super::rpc::Refused;
use super::{Expecting, Run};
use crate::team::live::claude::field;

/// Most commands of a turn that are followed.
const MAX_OPEN: usize = 256;

/// What the model did since it began a command, or since it last looked at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Since {
    Nothing,
    /// It thought or spoke.
    Words,
    /// It thought or spoke, then used another tool: it went on without the command.
    Another,
}

/// What an item says of the turn under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Seen {
    /// It is of this turn.
    Now,
    /// The end of a command an earlier turn left running.
    Earlier,
    /// The end of a command that was ended with its turn.
    Stopped,
}

#[derive(Debug, Default)]
pub(super) struct Commands {
    /// Begun in the turn under way and not over.
    open: Vec<(String, Since)>,
    /// Ended for an interruption; their end is still to come.
    stopped: HashSet<String>,
}

impl Commands {
    /// Takes in that `item` began or ended.
    pub(super) fn see(&mut self, item: &Value, is_done: bool) -> Seen {
        let kind = field(item, "type").unwrap_or_default();
        let id = field(item, "id").unwrap_or_default();
        if !is_done {
            self.began(kind, id);
            return Seen::Now;
        }
        if kind != "commandExecution" {
            return Seen::Now;
        }
        if self.stopped.remove(id) {
            return Seen::Stopped;
        }
        let before = self.open.len();
        self.open.retain(|(open, _)| open != id);
        if self.open.len() < before {
            Seen::Now
        } else {
            Seen::Earlier
        }
    }

    fn began(&mut self, kind: &str, id: &str) {
        let (from, to) = match kind {
            "agentMessage" | "reasoning" | "plan" => (Since::Nothing, Since::Words),
            // Nothing the model did, or a wait.
            "" | "userMessage" | "hookPrompt" | "contextCompaction" | "sleep" => return,
            _ => (Since::Words, Since::Another),
        };
        for (_, since) in &mut self.open {
            if *since == from {
                *since = to;
            }
        }
        if kind == "commandExecution" && self.open.len() < MAX_OPEN {
            self.open.push((id.to_owned(), Since::Nothing));
        }
    }

    /// The model looked at the command `id` again, or typed into it.
    pub(super) fn looked_at(&mut self, id: &str) {
        for (open, since) in &mut self.open {
            if open == id {
                *since = Since::Nothing;
            }
        }
    }

    /// The commands of the turn the model went on without.
    pub(super) fn left(&self) -> impl Iterator<Item = &str> {
        self.open
            .iter()
            .filter(|(_, since)| *since == Since::Another)
            .map(|(id, _)| id.as_str())
    }

    /// The turn is over: the commands it still waited for. In doubt it did.
    pub(super) fn turn_ended(&mut self) -> Vec<String> {
        std::mem::take(&mut self.open)
            .into_iter()
            .filter(|(_, since)| *since != Since::Another)
            .map(|(id, _)| id)
            .collect()
    }
}

impl Run<'_> {
    /// Asks which commands still run, to end those of `waited_for`. The next turn does not wait
    /// for that.
    pub(super) async fn end_commands(&mut self, waited_for: Vec<String>) {
        if waited_for.is_empty() {
            return;
        }
        let params = json!({"threadId": self.thread});
        if let Some(rpc) = &mut self.rpc {
            let id = rpc.ask("thread/backgroundTerminals/list", params).await;
            self.expecting.insert(id, Expecting::Terminals(waited_for));
        }
    }

    pub(super) async fn terminals_listed(
        &mut self,
        waited_for: &[String],
        result: Result<Value, Refused>,
    ) {
        let listed = match result {
            Ok(listed) => listed,
            Err(refused) => {
                // One too old for it: they end by themselves.
                tracing::debug!(code = refused.code, "codex did not list its commands");
                return;
            }
        };
        let terminals = listed.get("data").and_then(Value::as_array);
        for terminal in terminals.into_iter().flatten() {
            let (Some(id), Some(process)) =
                (field(terminal, "itemId"), field(terminal, "processId"))
            else {
                continue;
            };
            // Found by its item: the start of a command does not always name its process.
            if !waited_for.iter().any(|waited| waited == id) {
                continue;
            }
            let params = json!({"threadId": self.thread, "processId": process});
            let Some(rpc) = &mut self.rpc else {
                return;
            };
            // Its answer changes nothing: one that ended meanwhile is over too.
            rpc.ask("thread/backgroundTerminals/terminate", params)
                .await;
            self.commands.stopped.insert(id.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(id: &str) -> Value {
        json!({"type": "commandExecution", "id": id})
    }

    /// What a turn still waits for after `events`: `+a` command `a` began, `-a` it ended, `?a`
    /// the model looked at it, and anything else an item of that kind.
    fn waited_for(events: &str) -> Vec<String> {
        let mut commands = Commands::default();
        for event in events.split(' ') {
            if let Some(id) = event.strip_prefix('+') {
                commands.see(&command(id), false);
            } else if let Some(id) = event.strip_prefix('-') {
                commands.see(&command(id), true);
            } else if let Some(id) = event.strip_prefix('?') {
                commands.looked_at(id);
            } else {
                commands.see(&json!({"type": event, "id": "i"}), false);
            }
        }
        commands.turn_ended()
    }

    #[test]
    fn a_turn_waits_for_its_commands_until_it_goes_on_without_them() {
        for (events, expected) in [
            // A server, words, then something else.
            ("+a agentMessage +b", vec!["b"]),
            ("+a reasoning fileChange", vec![]),
            // Looked at again and again.
            ("+a reasoning ?a", vec!["a"]),
            ("+a reasoning mcpToolCall ?a", vec!["a"]),
            // Only talked about.
            ("+a agentMessage", vec!["a"]),
            // At once, or in a row without a word: nobody can tell which.
            ("+a +b", vec!["a", "b"]),
            // None of these is the model going on.
            ("+a reasoning sleep", vec!["a"]),
            ("+a reasoning userMessage contextCompaction", vec!["a"]),
            ("+a +b -a", vec!["b"]),
            ("+a -a", vec![]),
        ] {
            assert_eq!(waited_for(events), expected, "{events}");
        }
    }

    #[test]
    fn an_end_is_of_this_turn_an_earlier_one_or_was_asked_for() {
        let mut commands = Commands::default();
        for id in ["a", "b", "c"] {
            commands.see(&command(id), false);
        }
        assert_eq!(commands.see(&command("a"), true), Seen::Now);
        assert_eq!(commands.turn_ended(), ["b", "c"]);
        commands.stopped.insert("b".into());
        commands.see(&command("d"), false);
        assert_eq!(commands.see(&command("b"), true), Seen::Stopped);
        assert_eq!(commands.see(&command("c"), true), Seen::Earlier);
        assert_eq!(commands.turn_ended(), ["d"], "only its own");
    }
}
