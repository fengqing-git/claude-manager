//! `/effort ultracode`, the only switch of Ultracode. Through the plugin its words come back
//! empty, so a switch counts once the CLI's own words say so, in the reply or on the screen; the
//! CLI holds the command until it is idle (`ultracodeControl.ts`). A reply no switch waited for,
//! as when the person typed it in the terminal, is taken up from the screen for a moment.

use cm_chat_proto::ChatCommandResult;

use super::desktop_command::{DesktopSwitch, SwitchResult};
use super::effects::{CommandOutcome, CommandRefused};
use super::timers::Purpose;
use super::turn::millis_between;
use super::{Conversation, Request, UltracodeOutcome};
use crate::wire::BridgeCommand;

/// The CLI answers only once idle, so this counts from then: it is for an answer lost.
const ANSWER_WAIT_MS: u64 = 120_000;
const SCREEN_WAIT_MS: u64 = 3_000;
/// Words drawn this shortly before a reply are its outcome.
const DRAWN_BEFORE_MS: u64 = 10_000;
const MAX_SENTENCE_CHARS: usize = 300;

#[derive(Debug, Clone)]
pub(super) struct UltracodeSwitch {
    pub(super) key: String,
    is_on: bool,
    /// The reply before the switch: one after it may answer it.
    after_serial: u64,
    has_reply: bool,
    /// The newest outcome the screen drew since the switch began.
    seen: Option<UltracodeOutcome>,
}

#[derive(Debug, Clone)]
pub(super) struct UltracodeFollow {
    /// The way the reply named, when it named one.
    is_on: Option<bool>,
}

fn way_of(outcome: &UltracodeOutcome) -> Option<bool> {
    match outcome {
        UltracodeOutcome::On => Some(true),
        UltracodeOutcome::Off => Some(false),
        UltracodeOutcome::Refused(_) => None,
    }
}

/// Box drawing, `⎿` and `❯`: where the CLI's frame takes over from a sentence with no full stop.
fn is_frame(c: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&c) || c == '⎿' || c == '❯'
}

fn collapse_space(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut was_space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !was_space {
                collapsed.push(' ');
            }
            was_space = true;
        } else {
            collapsed.push(c);
            was_space = false;
        }
    }
    collapsed
}

fn sentence_at(text: &str) -> String {
    let start = cm_chat_proto::limits::cut_chars(text, MAX_SENTENCE_CHARS);
    let drawn = start.split(is_frame).next().unwrap_or_default();
    let mut chars = drawn.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if matches!(c, '.' | '!' | '?') && ends {
            return drawn[..at + c.len_utf8()].trim().to_owned();
        }
    }
    drawn.trim().to_owned()
}

/// The last outcome in what the CLI wrote, which the terminal may have wrapped anywhere.
pub(super) fn outcome_in(text: &str) -> Option<UltracodeOutcome> {
    const LEAD: &str = "Ultracode ";
    let text = collapse_space(text);
    let mut last = None;
    let mut from = 0;
    while let Some(found) = text[from..].find(LEAD) {
        let at = from + found;
        let after = &text[at + LEAD.len()..];
        let refusal = ["needs ", "isn't available ", "isn’t available "]
            .iter()
            .find(|lead| after.starts_with(**lead));
        let (outcome, length) = if after.starts_with("on (this session only)") {
            (Some(UltracodeOutcome::On), "on (this session only)".len())
        } else if after.starts_with("off.") {
            (Some(UltracodeOutcome::Off), "off.".len())
        } else if let Some(lead) = refusal {
            let sentence = sentence_at(&text[at..]);
            (Some(UltracodeOutcome::Refused(sentence)), lead.len())
        } else {
            (None, 0)
        };
        if outcome.is_some() {
            last = outcome;
        }
        from = at + LEAD.len() + length;
    }
    last
}

impl Conversation {
    pub(super) fn set_ultracode(&mut self, key: &str, is_on: bool) -> CommandOutcome {
        if self.switches.ultracode.is_some() {
            return Err(CommandRefused::Switching);
        }
        self.end_ultracode_follow();
        let after_serial = self
            .desktop
            .ultracode_reply
            .as_ref()
            .map_or(0, |reply| reply.serial);
        self.switches.ultracode = Some(UltracodeSwitch {
            key: key.to_owned(),
            is_on,
            after_serial,
            has_reply: false,
            seen: None,
        });
        let desktop = self.desktop_mut();
        desktop.is_switching_ultracode = true;
        desktop.ultracode_unanswered += 1;
        self.request(Request::Bridge(BridgeCommand::SetUltracode { is_on }));
        self.wait_for_ultracode();
        Ok(ChatCommandResult::Done)
    }

    fn wait_for_ultracode(&mut self) {
        let Some(switch) = &self.switches.ultracode else {
            return;
        };
        let wait = if switch.has_reply {
            SCREEN_WAIT_MS
        } else {
            ANSWER_WAIT_MS
        };
        self.start_timer(Purpose::UltracodeAnswer, wait);
    }

    /// The CLI runs what it held back once a turn is over: the wait starts again from there.
    pub(super) fn ultracode_turn_ended(&mut self) {
        self.wait_for_ultracode();
    }

    /// A reply was heard: a switch's answer, or what the CLI did with none waiting.
    pub(super) fn ultracode_replied(&mut self) {
        let Some(reply) = self.desktop.ultracode_reply.clone() else {
            return;
        };
        let said = outcome_in(&reply.text);
        if let Some(switch) = &mut self.switches.ultracode {
            if reply.serial <= switch.after_serial || reply.is_on != Some(switch.is_on) {
                return;
            }
            if said.is_some() {
                self.finish_ultracode(said);
                return;
            }
            switch.has_reply = true;
            self.wait_for_ultracode();
            return;
        }
        if let Some(said) = said {
            if let Some(is_on) = way_of(&said) {
                self.set_ultracode_shown(is_on);
            }
            return;
        }
        let recent = self
            .switches
            .drawn
            .clone()
            .filter(|(_, at)| millis_between(*at, self.now) <= DRAWN_BEFORE_MS);
        if let Some((drawn, _)) = recent
            && self.follow_drawn(reply.is_on, &drawn)
        {
            return;
        }
        self.switches.follow = Some(UltracodeFollow { is_on: reply.is_on });
        self.start_timer(Purpose::UltracodeFollow, SCREEN_WAIT_MS);
    }

    fn set_ultracode_shown(&mut self, is_on: bool) {
        if self.desktop.is_ultracode != is_on {
            self.desktop_mut().is_ultracode = is_on;
        }
    }

    /// The screen's word for a reply that named `is_on`, or none: true once it is that very way.
    fn follow_drawn(&mut self, is_on: Option<bool>, drawn: &UltracodeOutcome) -> bool {
        let Some(way) = way_of(drawn) else {
            return false;
        };
        if is_on.is_none_or(|is_on| is_on == way) {
            self.set_ultracode_shown(way);
        }
        is_on == Some(way)
    }

    pub(super) fn end_ultracode_follow(&mut self) {
        self.switches.follow = None;
        self.timers.cancel(Purpose::UltracodeFollow);
    }

    pub(super) fn on_ultracode_drawn(&mut self, outcome: UltracodeOutcome) {
        self.switches.drawn = Some((outcome.clone(), self.now));
        if let Some(switch) = &mut self.switches.ultracode {
            switch.seen = Some(outcome.clone());
            let is_answer = way_of(&outcome).is_none_or(|way| way == switch.is_on);
            if is_answer {
                self.finish_ultracode(Some(outcome));
            }
            return;
        }
        if let Some(follow) = self.switches.follow.clone()
            && self.follow_drawn(follow.is_on, &outcome)
        {
            self.end_ultracode_follow();
        }
    }

    pub(super) fn ultracode_timed_out(&mut self) {
        let Some(switch) = &self.switches.ultracode else {
            return;
        };
        if self.turn.is_running {
            self.wait_for_ultracode();
            return;
        }
        let said = switch.seen.clone().filter(|_| switch.has_reply);
        self.finish_ultracode(said);
    }

    /// `said`: the CLI's words, none when it gave none in time.
    fn finish_ultracode(&mut self, said: Option<UltracodeOutcome>) {
        let Some(switch) = self.switches.ultracode.take() else {
            return;
        };
        self.timers.cancel(Purpose::UltracodeAnswer);
        self.desktop_mut().is_switching_ultracode = false;
        let result = match said {
            None if !switch.has_reply => SwitchResult::Unconfirmed,
            None => SwitchResult::Failed { reason: None },
            Some(UltracodeOutcome::Refused(sentence)) => SwitchResult::Failed {
                reason: (!sentence.is_empty()).then_some(sentence),
            },
            Some(outcome) => {
                let is_on = outcome == UltracodeOutcome::On;
                self.set_ultracode_shown(is_on);
                if is_on == switch.is_on {
                    SwitchResult::Done
                } else {
                    SwitchResult::Failed { reason: None }
                }
            }
        };
        self.note_outcome(switch.key, DesktopSwitch::Ultracode, result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_last_outcome_however_the_terminal_wrapped_it() {
        assert_eq!(
            outcome_in("Ultracode\n  on (this session only)"),
            Some(UltracodeOutcome::On)
        );
        assert_eq!(
            outcome_in("Ultracode on (this session only) … Ultracode off."),
            Some(UltracodeOutcome::Off)
        );
        assert_eq!(
            outcome_in("⎿ Ultracode needs a Max plan. Upgrade at claude.ai\n"),
            Some(UltracodeOutcome::Refused(
                "Ultracode needs a Max plan.".to_owned()
            ))
        );
        assert_eq!(
            outcome_in("Ultracode isn’t available for this model ────"),
            Some(UltracodeOutcome::Refused(
                "Ultracode isn’t available for this model".to_owned()
            ))
        );
        assert_eq!(outcome_in("Ultracode is great"), None);
        assert_eq!(outcome_in("Ultracode needs"), None);
    }
}
