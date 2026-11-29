//! Fast mode and the output style: the plugin runs the CLI's `/fast` and `/output-style`, which
//! the CLI holds until the session is idle. A switch counts once the CLI's own word confirms it:
//! the plugin's answer, else for fast mode what the screen drew (`sessionModes.ts`). While fast
//! mode waits for its answer, a dialog the CLI opens is the person's to answer.

use cm_chat_proto::ChatCommandResult;

use super::controls::{DialogAction, Watch};
use super::desktop::fast_words;
use super::desktop_command::{DesktopSwitch, SwitchResult, first_sentence};
use super::effects::{CommandOutcome, CommandRefused};
use super::input::TerminalDialog;
use super::timers::Purpose;
use super::{Conversation, Request};
use crate::wire::BridgeCommand;

const ANSWER_WAIT_MS: u64 = 120_000;
const SCREEN_WAIT_MS: u64 = 3_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FastStage {
    Answer,
    Screen,
}

#[derive(Debug, Clone)]
pub(super) struct FastSwitch {
    pub(super) key: String,
    is_on: bool,
    request_id: String,
    stage: FastStage,
    /// The newest word the screen drew since the switch began.
    seen: Option<bool>,
    watch: Watch,
}

#[derive(Debug, Clone)]
pub(super) struct StyleSwitch {
    pub(super) key: String,
    name: String,
    request_id: String,
}

/// The CLI's default style: none named, or `default` in any case.
fn is_default_style(name: Option<&str>) -> bool {
    name.is_none_or(|name| name.trim().eq_ignore_ascii_case("default"))
}

fn style_key(name: Option<&str>) -> Option<String> {
    (!is_default_style(name)).then(|| name.unwrap_or_default().to_lowercase())
}

impl Conversation {
    pub(super) fn set_fast(&mut self, key: &str, is_on: bool) -> CommandOutcome {
        if self.switches.fast.is_some() {
            return Err(CommandRefused::Switching);
        }
        let request_id = self.next_request_id("f");
        self.switches.fast = Some(FastSwitch {
            key: key.to_owned(),
            is_on,
            request_id: request_id.clone(),
            stage: FastStage::Answer,
            seen: None,
            watch: self.controls.watch(),
        });
        self.desktop_mut().modes.is_switching_fast = true;
        self.request(Request::Bridge(BridgeCommand::SetFast {
            request_id,
            is_on,
        }));
        self.start_timer(Purpose::FastAnswer, ANSWER_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    /// The plugin's answer to a `set_fast`; false when it answers no switch of this one's.
    pub(super) fn fast_answered(
        &mut self,
        request_id: Option<&str>,
        text: &str,
        setting: Option<bool>,
    ) -> bool {
        let Some(switch) = &self.switches.fast else {
            return false;
        };
        if switch.stage != FastStage::Answer || request_id != Some(switch.request_id.as_str()) {
            return false;
        }
        let is_on = switch.is_on;
        if let Some(said) = fast_words(text).last().copied() {
            self.fast_said(said);
        } else if let Some(refusal) = first_sentence(text) {
            self.finish_fast(SwitchResult::Failed {
                reason: Some(refusal),
            });
        } else if setting == Some(is_on) {
            self.fast_said(is_on);
        } else {
            self.look_for_fast();
        }
        true
    }

    /// No word from the plugin: the screen may still show what the CLI said.
    fn look_for_fast(&mut self) {
        let Some(switch) = &mut self.switches.fast else {
            return;
        };
        if let Some(seen) = switch.seen {
            self.fast_said(seen);
            return;
        }
        switch.stage = FastStage::Screen;
        self.start_timer(Purpose::FastAnswer, SCREEN_WAIT_MS);
    }

    fn fast_said(&mut self, said: bool) {
        let Some(switch) = &self.switches.fast else {
            return;
        };
        let result = if said == switch.is_on {
            SwitchResult::Done
        } else {
            SwitchResult::Failed { reason: None }
        };
        self.desktop_mut().modes.is_fast = Some(said);
        self.finish_fast(result);
    }

    fn finish_fast(&mut self, result: SwitchResult) {
        let Some(switch) = self.switches.fast.take() else {
            return;
        };
        self.timers.cancel(Purpose::FastAnswer);
        self.desktop_mut().modes.is_switching_fast = false;
        self.note_outcome(switch.key, DesktopSwitch::Fast, result);
    }

    pub(super) fn fast_timed_out(&mut self) {
        match self.switches.fast.as_ref().map(|switch| switch.stage) {
            Some(FastStage::Answer) => self.look_for_fast(),
            Some(FastStage::Screen) => self.finish_fast(SwitchResult::Unconfirmed),
            None => {}
        }
    }

    /// Fast mode as the CLI's words last drew it.
    pub(super) fn on_fast_drawn(&mut self, is_fast: bool) {
        self.desktop_mut().modes.is_fast = Some(is_fast);
        let Some(switch) = &mut self.switches.fast else {
            return;
        };
        switch.seen = Some(is_fast);
        if switch.stage == FastStage::Screen {
            self.fast_said(is_fast);
        }
    }

    /// The screen drew the CLI turning fast mode down: a switch on its way failed, for the
    /// reason drawn. Fast mode itself stays as it was.
    pub(super) fn on_fast_refused(&mut self, sentence: &str) {
        if self.switches.fast.is_none() {
            return;
        }
        self.finish_fast(SwitchResult::Failed {
            reason: first_sentence(sentence),
        });
    }

    /// Turning fast mode on can switch the model, which the CLI may ask about first: the person
    /// answers whatever it asks while the switch waits for its answer.
    pub(super) fn fast_dialog(&mut self, dialog: Option<&TerminalDialog>) -> Option<DialogAction> {
        let switch = self.switches.fast.as_mut()?;
        if switch.stage != FastStage::Answer || switch.watch.done.is_some() {
            return None;
        }
        if !switch.watch.is_armed {
            switch.watch.is_armed = dialog.is_none();
            return None;
        }
        dialog?;
        switch.watch.done = Some(DialogAction::Show);
        Some(DialogAction::Show)
    }

    pub(super) fn set_output_style(&mut self, key: &str, name: &str) -> CommandOutcome {
        if self.switches.style.is_some() {
            return Err(CommandRefused::Switching);
        }
        let request_id = self.next_request_id("s");
        self.switches.style = Some(StyleSwitch {
            key: key.to_owned(),
            name: name.to_owned(),
            request_id: request_id.clone(),
        });
        self.desktop_mut().modes.is_switching_style = true;
        self.request(Request::Bridge(BridgeCommand::SetOutputStyle {
            request_id,
            name: name.to_owned(),
        }));
        self.start_timer(Purpose::StyleAnswer, ANSWER_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    /// `/output-style` ran for a switch: `current` is the style in force.
    pub(super) fn style_answered(&mut self, request_id: &str, current: Option<&str>, text: &str) {
        let is_ours = self
            .switches
            .style
            .as_ref()
            .is_some_and(|switch| switch.request_id == request_id);
        if !is_ours {
            return;
        }
        let Some(switch) = self.switches.style.take() else {
            return;
        };
        let result = if style_key(current) == style_key(Some(&switch.name)) {
            self.desktop_mut().modes.output_style = current
                .filter(|name| !is_default_style(Some(name)))
                .map(str::to_owned);
            SwitchResult::Done
        } else {
            SwitchResult::Failed {
                reason: first_sentence(text),
            }
        };
        self.end_style(switch, result);
    }

    pub(super) fn style_timed_out(&mut self) {
        if let Some(switch) = self.switches.style.take() {
            self.end_style(switch, SwitchResult::Unconfirmed);
        }
    }

    fn end_style(&mut self, switch: StyleSwitch, result: SwitchResult) {
        self.timers.cancel(Purpose::StyleAnswer);
        self.desktop_mut().modes.is_switching_style = false;
        self.note_outcome(switch.key, DesktopSwitch::OutputStyle, result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_default_in_any_case_for_no_style() {
        assert_eq!(style_key(None), None);
        assert_eq!(style_key(Some(" Default ")), None);
        assert_eq!(style_key(Some("Concise")), Some("concise".to_owned()));
    }
}
