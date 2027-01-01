//! What comes over the way: the program's lines go to the engine as they are, and the keeper's
//! own words say how the program and its worktree fare, or answer the service's questions.

use cm_chat::agy::{AgyFact, AgyInput};
use serde_json::Value;

use super::link::Stage;
use super::refusals::{self, text};
use super::runner::AgyRunner;
use super::wire::Heard;
use crate::chat::recovery::Breakage;

impl AgyRunner {
    pub(super) async fn on_heard(&mut self, heard: Heard) {
        match heard {
            Heard::Line(line, value) => {
                if value.is_null() {
                    self.counters.unreadable_lines += 1;
                }
                if self.is_followed {
                    self.feed(AgyInput::Line { line, value }).await;
                    self.linked();
                }
            }
            Heard::Word(word) => self.on_word(&word).await,
            Heard::Nothing | Heard::Gap => {}
        }
    }

    async fn on_word(&mut self, word: &Value) {
        if word.get("requestId").is_some() {
            self.asking.hear(word);
            return;
        }
        if self.link.has_begun() {
            self.is_turned_away = false;
        }
        match text(word, "type") {
            Some("joined") => {
                // Whoever was signed in as the program began may not be any more.
                let is_passed_on =
                    self.link.is_beginning() && !self.is_closing && self.is_outdated();
                self.link.joined(!is_passed_on);
                // It may not have heard that before the way broke.
                self.tell_name();
                self.say_unasked();
                if is_passed_on {
                    self.pass_on().await;
                }
                if self.is_linked && !self.link.is_ending() {
                    self.host.set_recovery(None);
                }
            }
            Some("ready") => {
                self.link.joined(true);
                self.say_unasked();
            }
            Some("worktree_opened") => self.worktree_opened(word).await,
            // Said again to every relay.
            Some("started") if self.link.stage == Stage::Starting => {
                self.link.stage = Stage::Up;
                self.is_followed = true;
                self.feed(AgyInput::Fact(AgyFact::RelayOpened)).await;
            }
            Some("stale") if self.link.is_up() => self.read_anew().await,
            Some("exited") => self.program_exited(word).await,
            Some("failed") => self.not_started(word).await,
            Some("ended" | "gone") => {
                self.link.is_gone();
                if self.link.is_ending() || self.is_closing {
                    self.program_ended().await;
                } else if self.link.is_wanted() {
                    self.broke(Breakage::BridgeEnded).await;
                }
            }
            Some("trouble") => {
                tracing::warn!(host = %self.host.id, kind = text(word, "kind"), "the keeper of a conversation with Antigravity could not take something");
            }
            _ => {}
        }
    }

    /// Its keeper stays until it is told to go.
    async fn program_exited(&mut self, exited: &Value) {
        if !self.link.is_wanted() {
            return;
        }
        let code = exited.get("code").and_then(Value::as_i64);
        tracing::warn!(host = %self.host.id, code, "the program of a conversation with Antigravity ended by itself");
        match refusals::never_spoke(exited) {
            Some(error) if !self.is_closing && !self.conversation.is_ended() => {
                self.refuse(error).await;
            }
            _ => self.broke(Breakage::BridgeEnded).await,
        }
    }

    /// Nor was there ever a program.
    async fn not_started(&mut self, failed: &Value) {
        if !self.link.is_joined() {
            // The relay itself says so: it began no keeper, and ended the one there was.
            self.link.is_gone();
        }
        let folder = self.conversation.cwd().to_owned();
        let error = refusals::not_started(failed, &folder);
        tracing::warn!(host = %self.host.id, code = %error.code, "the program of a conversation with Antigravity was not started");
        self.refuse(error).await;
    }

    /// Hands on what was asked before anybody was there to hear it.
    pub(super) fn say_unasked(&mut self) {
        for line in std::mem::take(&mut self.unasked) {
            self.link.write(line.into());
        }
        if self.is_closing && !self.link.is_wanted() && !self.link.is_ending() {
            self.link.finish();
        }
    }
}
