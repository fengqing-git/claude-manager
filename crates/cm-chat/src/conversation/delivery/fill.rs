//! What the plugin is asked about the terminal's box: to put a message's words there, whether they
//! stand there, to empty it.
//!
//! The plugin runs inside `claude`. One that is slow is so because all of `claude` is, as when its
//! Linux has too much to do: a paste would be read no sooner, and what the plugin was asked for
//! still comes, in its order. Words it says nothing of are therefore not pasted beside it. It is
//! asked again whether the box holds them by now, and they are entered as they stand there. Once
//! it says that the box is empty, it is asked for them anew: a paste is lost while the terminal
//! shows a view of the CLI's own over the box, such as its transcript. They are pasted, as the
//! person would, only when it cannot tell, or was asked [`MAX_ASKED`] times and said nothing.
//!
//! What it was first asked for may still come. It is asked once more before the Enter, so that
//! words it did put in are not sent twice; should they come only after the Enter, they are taken
//! out again. One that says nothing then either counts as silent until it answers anything: it is
//! asked to empty the box before each message, and one it does not answer about is pasted at once.
//!
//! The person may send words the plugin says nothing of before we do, and the CLI ask something in
//! its terminal right after: an Enter would answer that. Words nobody saw in the box are therefore
//! not entered while it asks, as told or as the screen shows it, and are asked about anew after it.

use super::{Delivery, ENTER_WAIT_MS, Left, Outgoing, Stage};
use crate::conversation::menu::{Holder, Menu};
use crate::conversation::timers::Purpose;
use crate::conversation::typing::{as_prompt, has_mention, pasted, sanitize};
use crate::conversation::{Conversation, Request};
use crate::wire::{BridgeCommand, FillMode, FillRefusal};

/// The plugin has this long to answer about the box before it is asked again.
pub(in crate::conversation) const FILL_WAIT_MS: u64 = 5000;
/// How often it is asked about the same words before they go without it.
pub(in crate::conversation) const MAX_ASKED: usize = 5;
/// One that answers again is given this long to get to what it was asked last.
const CATCH_UP_MS: u64 = 25_000;
/// How often it is asked to put the same words into a box that turns out to be empty.
const MAX_FILLS: u8 = 3;

/// Something the plugin was asked and did not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    request_id: String,
    /// Only whether the box holds the words, not to put them there.
    is_look: bool,
}

/// What was done to get a message's words into the box.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Tried {
    /// What the plugin was asked since the words last went there, oldest first.
    asked: Vec<Asked>,
    /// What it was asked before that: it may put them there yet.
    before: Vec<Asked>,
    /// How often it was asked for them.
    fills: u8,
    /// The words were pasted, whatever comes of that.
    pub(super) is_pasted: bool,
    /// The plugin saw them stand there.
    pub(super) is_seen: bool,
    /// The screen shows a question of the CLI's, which an Enter answers.
    is_covered: bool,
}

impl Tried {
    /// The Enter takes what was pasted along: only what was asked for may come behind it.
    pub(super) fn entered(self) -> Self {
        Self {
            is_pasted: false,
            ..self
        }
    }

    /// They were pasted, and may be in the box or not.
    fn is_unseen(&self) -> bool {
        self.is_pasted && !self.is_seen
    }

    fn is_unheard(&self, request_id: &str) -> bool {
        let mut unheard = self.before.iter().chain(&self.asked);
        unheard.any(|asked| asked.request_id == request_id)
    }

    /// What it was asked under `request_id` is answered; that, when it was asked since the words
    /// last went there.
    fn heard(&mut self, request_id: &str) -> Option<Asked> {
        self.before.retain(|asked| asked.request_id != request_id);
        let mut asked = self.asked.iter();
        let at = asked.position(|asked| asked.request_id == request_id)?;
        Some(self.asked.remove(at))
    }

    /// The words go there once more: what was asked so far tells nothing of that.
    fn goes_anew(&mut self) {
        self.before.append(&mut self.asked);
    }

    pub(super) fn into_unheard(self) -> Vec<String> {
        let unheard = self.before.into_iter().chain(self.asked);
        unheard.map(|asked| asked.request_id).collect()
    }
}

impl Delivery {
    /// How often the plugin is asked before its silence counts.
    pub(super) fn patience(&self) -> usize {
        if self.is_silent { 1 } else { MAX_ASKED }
    }

    /// Nobody knows whether the box holds what was pasted there.
    pub(in crate::conversation) fn is_unseen(&self) -> bool {
        let tried = match self.stage() {
            Some(Stage::Filling(tried) | Stage::Entering(tried)) => tried,
            _ => return false,
        };
        tried.is_unseen()
    }

    /// Whether the screen shows a question over the box.
    pub(in crate::conversation) fn covers_box(&mut self, is_covered: bool) {
        if let Some((_, Stage::Filling(tried) | Stage::Entering(tried))) = &mut self.current {
            tried.is_covered = is_covered;
        }
    }
}

impl Conversation {
    /// The plugin empties the box only when it holds nothing but pictures and `words`.
    pub(in crate::conversation) fn clear_box(&mut self, words: &str) {
        self.empty_box(&Left::typed(words));
    }

    pub(super) fn empty_box(&mut self, over: &Left) -> String {
        let request_id = self.next_request_id("p");
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id: request_id.clone(),
            text: " ".to_owned(),
            mode: FillMode::Replace,
            over: Some(over.words.clone()),
            is_pasted: over.is_pasted,
        }));
        request_id
    }

    /// The words into the box: replacing it when they go alone, after the images when not. A
    /// trailing space keeps the CLI's own menus from taking the Enter. A command goes in the same
    /// way: typed past the plugin it is lost in a dialog, or sent as the end of a draft.
    pub(super) fn enter_words(&mut self) {
        let Some(outgoing) = self.outgoing() else {
            return;
        };
        if outgoing.text.is_empty() {
            self.entering(Tried::default());
        } else if self.delivery.is_silent {
            self.paste_and_enter(Tried::default());
        } else {
            self.ask_to_fill(Tried::default());
        }
    }

    fn ask_to_fill(&mut self, mut tried: Tried) {
        tried.goes_anew();
        tried.fills += 1;
        self.ask_plugin(tried, false);
    }

    fn ask_to_look(&mut self, tried: Tried) {
        self.ask_plugin(tried, true);
    }

    fn ask_plugin(&mut self, mut tried: Tried, is_look: bool) {
        let Some(outgoing) = self.outgoing().cloned() else {
            return;
        };
        let request_id = self.ask_about_words(&outgoing, is_look, tried.is_pasted && is_look);
        tried.asked.push(Asked {
            request_id,
            is_look,
        });
        self.stage(Stage::Filling(tried));
        self.start_timer(Purpose::Delivery, FILL_WAIT_MS);
    }

    /// Asks the plugin for the words of `outgoing`, or only whether the box holds them. Pasted
    /// since, they may stand there twice: once is enough. What it was asked under.
    pub(super) fn ask_about_words(
        &mut self,
        outgoing: &Outgoing,
        is_look: bool,
        is_pasted: bool,
    ) -> String {
        let words = sanitize(&outgoing.text);
        let (text, mode) = if outgoing.images.is_empty() {
            (format!("{} ", as_prompt(&words)), FillMode::Replace)
        } else {
            (format!(" {words} "), FillMode::Append)
        };
        let request_id = self.next_request_id("p");
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id: request_id.clone(),
            text,
            mode,
            over: is_look.then_some(words),
            is_pasted,
        }));
        request_id
    }

    /// An Enter for these words may find the box empty and answer what the CLI asks.
    pub(super) fn might_answer(&self, tried: &Tried) -> bool {
        tried.is_unseen()
            && (tried.is_covered
                || self.trust.is_some()
                || self.menu.as_ref().is_some_and(Menu::takes_enter)
                || matches!(self.holder(), Holder::Card | Holder::Confirmation))
    }

    /// Nothing was heard in time of any of what it was asked.
    pub(super) fn words_unanswered(&mut self, mut tried: Tried) {
        if self.might_answer(&tried) {
            // What was asked so far tells nothing of the box after that.
            tried.goes_anew();
            self.stage(Stage::Filling(tried));
            self.start_timer(Purpose::Delivery, FILL_WAIT_MS);
        } else if tried.is_pasted && !tried.asked.is_empty() {
            // Slower than anyone waits for, or gone.
            self.delivery.is_silent = true;
            self.entering(tried);
        } else if tried.asked.len() < MAX_ASKED {
            self.ask_to_look(tried);
        } else {
            self.paste_and_ask(tried);
        }
    }

    pub(in crate::conversation) fn on_prompt_filled(
        &mut self,
        request_id: &str,
        is_filled: bool,
        refusal: Option<FillRefusal>,
    ) {
        self.delivery.is_silent = false;
        if self.box_looked_at(request_id, is_filled, refusal)
            || self.entered_looked_for(request_id, is_filled, refusal)
            || self.refused_looked_for(request_id, is_filled)
        {
            return;
        }
        self.plugin_answers();
        let refusal = refusal.filter(|_| !is_filled);
        match self.delivery.stage().cloned() {
            Some(Stage::Clearing {
                asked,
                over,
                others,
            }) if asked.iter().any(|id| id == request_id) => {
                self.box_cleared(is_filled, refusal, &over, others);
            }
            Some(Stage::Filling(mut tried)) if tried.is_unheard(request_id) => {
                if let Some(Asked { is_look, .. }) = tried.heard(request_id) {
                    self.words_answered(tried, is_look, is_filled, refusal);
                } else if is_filled && !tried.is_pasted {
                    // It was at it still as it found the box empty: they stand there by now.
                    self.words_answered(tried, false, true, None);
                } else {
                    // What it was asked since tells what the box holds, and comes, now that it
                    // answers.
                    let is_to_come = tried.is_pasted && !tried.asked.is_empty();
                    self.stage(Stage::Filling(tried));
                    if is_to_come {
                        self.start_timer(Purpose::Delivery, CATCH_UP_MS);
                    }
                }
            }
            Some(Stage::Entering(mut tried)) if tried.is_unheard(request_id) => {
                tried.heard(request_id);
                self.stage(Stage::Entering(tried));
            }
            _ => self.answered_late(request_id, is_filled),
        }
    }

    fn words_answered(
        &mut self,
        mut tried: Tried,
        is_look: bool,
        is_filled: bool,
        refusal: Option<FillRefusal>,
    ) {
        self.timers.cancel(Purpose::Delivery);
        if is_filled {
            self.menu_gone();
            tried.is_seen = true;
            self.entering(tried);
            return;
        }
        match refusal {
            Some(FillRefusal::Dialog) => {
                self.leave_words(tried);
                self.turned_away_by_dialog();
            }
            // Whatever became of what was tried.
            Some(FillRefusal::Absent) if tried.fills < MAX_FILLS => self.ask_to_fill(tried),
            // With the words pasted beside it there is no telling them from the person's.
            _ if tried.is_pasted => self.entering(tried),
            // They may have come after all.
            Some(FillRefusal::Draft) if !is_look && tried.fills > 1 => self.ask_to_look(tried),
            Some(FillRefusal::Draft) => {
                self.leave_words(tried);
                if self.delivery.late.has_landed() {
                    // An earlier message's, come there since the box was emptied.
                    self.begin_typing();
                } else {
                    self.turned_away_by_draft();
                }
            }
            _ if is_look => self.paste_and_ask(tried),
            _ => self.paste_and_enter(tried),
        }
    }

    /// The message goes no further now, and its words may stand in the box all the same.
    fn leave_words(&mut self, tried: Tried) {
        if let Some(outgoing) = self.outgoing() {
            let words = outgoing.text.clone();
            self.expect_late(tried, &words, false);
        }
    }

    /// The words go in as the person would paste them; false when a dialog keeps a command out.
    fn paste_words(&mut self, tried: &mut Tried) -> bool {
        let Some(outgoing) = self.outgoing() else {
            return false;
        };
        if outgoing.is_command() && self.terminal_need().is_some() {
            self.leave_words(std::mem::take(tried));
            self.turned_away_by_dialog();
            return false;
        }
        let words = sanitize(&outgoing.text);
        let tail = if has_mention(&outgoing.text) { " " } else { "" };
        let typed = if outgoing.images.is_empty() {
            format!("{}{tail}", as_prompt(&words))
        } else {
            format!(" {words}{tail}")
        };
        self.request(Request::Type(pasted(&typed)));
        tried.goes_anew();
        tried.is_pasted = true;
        true
    }

    /// The box holds none of them, nor will it.
    fn paste_and_enter(&mut self, mut tried: Tried) {
        if self.paste_words(&mut tried) {
            self.entering(tried);
        }
    }

    /// Nobody knows whether the box holds them: before the Enter the plugin has them stand there
    /// once.
    fn paste_and_ask(&mut self, mut tried: Tried) {
        if self.paste_words(&mut tried) {
            self.ask_to_look(tried);
        }
    }

    /// Takes back what is going in, with what the box holds of its words by now.
    pub(in crate::conversation) fn take_out_of_box(&mut self) -> Option<Outgoing> {
        let tried = match self.delivery.stage() {
            Some(Stage::Filling(tried) | Stage::Entering(tried)) => tried.clone(),
            _ => Tried::default(),
        };
        let outgoing = self.take_outgoing()?;
        self.take_words_out(tried, &outgoing.text, true);
        Some(outgoing)
    }

    /// The message was taken back: its words leave the box, or do once they come.
    pub(super) fn take_words_out(&mut self, tried: Tried, text: &str, are_in: bool) {
        if text.is_empty() {
            return;
        }
        if are_in || tried.is_pasted {
            self.empty_box(&Left {
                is_pasted: tried.is_pasted,
                ..Left::typed(&sanitize(text))
            });
        }
        self.expect_late(tried, text, false);
    }

    /// The box holds it already: Enter alone.
    pub(in crate::conversation) fn enter_as_it_stands(&mut self, outgoing: Outgoing) {
        let tried = Tried {
            is_seen: true,
            ..Tried::default()
        };
        self.delivery.current = Some((outgoing, Stage::Entering(tried)));
        self.start_timer(Purpose::Delivery, ENTER_WAIT_MS);
    }
}
