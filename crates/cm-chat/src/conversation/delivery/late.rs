//! Words the box may hold though their message went another way, or nowhere: the plugin was asked
//! for them and said nothing yet, or they stand there with an Enter that did nothing. They leave
//! it once they are known to be in the way, and at the latest before the next message goes in.
//!
//! What the plugin is asked passes what it is at when that takes too long: a box it finds empty
//! may get such words yet.
//!
//! A message that is over may stand there too, and is no draft of the person's ([`Own`]).

use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{Timestamp, notice};

use super::fill::Tried;
use super::{Delivery, Left};
use crate::conversation::reach::holds;
use crate::conversation::turn::millis_between;
use crate::conversation::typing::{is_command, sanitize};
use crate::conversation::{Conversation, Request};
use crate::wire::{BridgeCommand, FillMode};

/// So many messages' words are kept in mind.
const MAX_LATE: usize = 4;
/// What the plugin said nothing of comes within this time, if at all.
const STILL_COMING_MS: u64 = 120_000;

#[derive(Debug, Clone)]
struct Words {
    text: String,
    /// When they went there.
    at: Timestamp,
    /// What the plugin was asked and did not answer: it may put them there yet.
    unheard: Vec<String>,
    is_pasted: bool,
    /// Their Enter was pressed, and the CLI did not say yet that it took them: what stands in the
    /// box may still be waiting for it.
    is_untold: bool,
    /// The plugin said since that it put them there.
    has_landed: bool,
}

/// Oldest first.
#[derive(Debug, Default)]
pub(super) struct Late(Vec<Words>);

impl Late {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn bytes(&self) -> usize {
        self.0.iter().map(|words| words.text.len()).sum()
    }

    pub(super) fn texts(&self) -> Vec<String> {
        self.0.iter().map(|words| words.text.clone()).collect()
    }

    /// Those that nothing in the box can be all there is of, one by one and together. What was
    /// pasted may stand behind those before it.
    pub(super) fn to_clear(&self) -> Vec<Left> {
        let mut left: Vec<Left> = Vec::new();
        let mut is_pasted = false;
        for words in self.0.iter().rev().filter(|words| !words.is_untold) {
            is_pasted |= words.is_pasted;
            left.push(Left {
                is_pasted,
                ..Left::typed(&words.text)
            });
        }
        left.reverse();
        if left.len() > 1 {
            let texts: Vec<&str> = left.iter().map(|left| left.words.as_str()).collect();
            left.insert(0, Left::typed(&texts.join(" ")));
        }
        left
    }

    /// The plugin put any of them there, and nobody took them out since.
    pub(super) fn has_landed(&self) -> bool {
        self.0.iter().any(|words| words.has_landed)
    }

    /// The box is empty by `now`.
    pub(super) fn is_cleared(&mut self, now: Timestamp) {
        self.0.retain(|words| {
            !words.unheard.is_empty() && millis_between(words.at, now) < STILL_COMING_MS
        });
        for words in &mut self.0 {
            words.is_pasted = false;
            words.has_landed = false;
        }
    }

    fn expect(&mut self, words: Words) {
        self.0.retain(|known| known.text != words.text);
        self.0.push(words);
        self.0.sort_by_key(|words| words.at);
        let more = self.0.len().saturating_sub(MAX_LATE);
        self.0.drain(..more);
    }

    fn known(&mut self, text: &str) -> Option<&mut Words> {
        self.0.iter_mut().find(|words| words.text == text)
    }

    /// The Enter of `text` did nothing: what the box will hold of it waits for none.
    pub(super) fn entered_in_vain(&mut self, text: &str) {
        if let Some(words) = self.known(&sanitize(text)) {
            words.is_untold = false;
        }
    }

    /// The same, and the box may hold it as it was entered at `at`.
    pub(super) fn may_stand(&mut self, text: &str, is_pasted: bool, at: Timestamp) {
        let text = sanitize(text);
        if let Some(words) = self.known(&text) {
            words.is_untold = false;
            words.is_pasted |= is_pasted;
        } else {
            self.expect(Words {
                text,
                at,
                unheard: Vec::new(),
                is_pasted,
                is_untold: false,
                has_landed: false,
            });
        }
    }
}

/// A message that is over.
#[derive(Debug)]
struct Over {
    left: Left,
    /// Nothing came of it as far as is known, and nobody was told of that.
    is_unsaid: bool,
}

/// The messages entered last that nobody follows any more. The CLI gives one back to its box when a
/// hook of the person's refuses it or its turn is stopped at once, and one whose Enter did nothing
/// stands there still: found there, it makes way for the next.
#[derive(Debug, Default)]
pub(super) struct Own(Vec<Over>);

impl Own {
    pub(super) fn note(&mut self, left: Left, is_unsaid: bool) {
        if left.words.trim().is_empty() {
            return;
        }
        self.0.retain(|known| known.left.words != left.words);
        self.0.push(Over { left, is_unsaid });
        let more = self.0.len().saturating_sub(MAX_LATE);
        self.0.drain(..more);
    }

    /// Nobody follows `text` any more, as it was typed. The CLI may have it all the same, and tell
    /// of it or give it back later.
    pub(super) fn is_let_go(&mut self, text: &str, is_unsaid: bool) {
        self.note(Left::typed(&sanitize(text)), is_unsaid);
    }

    /// The person was told that nothing came of `text`.
    pub(super) fn is_given_up(&mut self, text: &str) {
        let words = sanitize(text);
        self.is_said(|said| said == words);
        if self.0.iter().all(|over| over.left.words != words) {
            self.note(Left::typed(&words), false);
        }
    }

    /// Whether the CLI's `row` says one of them.
    pub(super) fn is_in(&self, row: &str) -> bool {
        self.0.iter().any(|over| holds(row, &over.left.words))
    }

    /// What the box may hold of them, the last first.
    pub(super) fn last(&self) -> Option<Left> {
        self.0.last().map(|over| over.left.clone())
    }

    /// The box was looked at for `words`, once and for all. Whether the person is to be told when
    /// they stood there.
    pub(super) fn is_looked_for(&mut self, words: &str) -> bool {
        let at = self.0.iter().position(|over| over.left.words == words);
        at.is_some_and(|at| self.0.remove(at).is_unsaid)
    }

    /// The CLI had what `row` says: that stands there as it gives it back, if at all.
    fn was_told(&mut self, row: &str) {
        for over in &mut self.0 {
            over.left.is_pasted &= !holds(row, &over.left.words);
        }
    }

    /// Something came of those that `are_they`, or the person knows that nothing did.
    fn is_said(&mut self, are_they: impl Fn(&str) -> bool) {
        for over in &mut self.0 {
            over.is_unsaid &= !are_they(&over.left.words);
        }
    }

    pub(super) fn bytes(&self) -> usize {
        self.0.iter().map(|over| over.left.words.len()).sum()
    }
}

/// Messages the CLI took and began no turn with in time, by what the plugin was asked: whether they
/// stand in the box again.
#[derive(Debug, Default)]
pub(super) struct Refused(Vec<(String, String)>);

impl Refused {
    pub(super) fn bytes(&self) -> usize {
        self.0.iter().map(|(_, text)| text.len()).sum()
    }
}

/// The name of the command that `words` are.
fn name_of(words: &str) -> Option<&str> {
    words.split_whitespace().next()?.strip_prefix('/')
}

impl Delivery {
    /// The CLI told of command `name`.
    pub(in crate::conversation) fn command_ran(&mut self, name: &str) {
        let name = name.trim_start_matches('/');
        self.own.is_said(|words| name_of(words) == Some(name));
    }

    /// A turn or a compaction begins, which may be what a command was for.
    pub(in crate::conversation) fn commands_ran(&mut self) {
        self.own.is_said(is_command);
    }

    /// Claude reads what `row` says.
    pub(in crate::conversation) fn was_read(&mut self, row: &str) {
        self.own.is_said(|words| holds(row, words));
    }
}

impl Conversation {
    /// A hook of the person's is at `text` yet, or refused it: the CLI tells nobody of that.
    pub(super) fn look_for_refused(&mut self, text: String) {
        let words = sanitize(&text);
        if words.is_empty() {
            return;
        }
        let request_id = self.next_request_id("p");
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id: request_id.clone(),
            text: words.clone(),
            mode: FillMode::Replace,
            over: Some(words),
            is_pasted: false,
        }));
        let refused = &mut self.delivery.refused.0;
        refused.push((request_id, text));
        refused.drain(..refused.len().saturating_sub(MAX_LATE));
    }

    /// The plugin's answer about those; false when it is not about one.
    pub(super) fn refused_looked_for(&mut self, request_id: &str, is_filled: bool) -> bool {
        let mut refused = self.delivery.refused.0.iter();
        let Some(at) = refused.position(|(id, _)| id == request_id) else {
            return false;
        };
        let (_, text) = self.delivery.refused.0.remove(at);
        if is_filled {
            let words = sanitize(&text);
            self.delivery.own.is_said(|said| said == words);
            self.nothing_came_of(&text);
        }
        true
    }

    /// A message the CLI took, or a command, stands in the box all the same. One that a turn was
    /// handed goes in again after it.
    pub(super) fn nothing_came_of(&mut self, text: &str) {
        self.delivery.turn_due = None;
        if !self.reach.has_words(text) {
            self.add_notice(notice::TURN_NOT_STARTED, queue_preview(text));
        }
    }

    /// `text` went another way, or nowhere, and what was `tried` may have it stand in the box yet.
    pub(super) fn expect_late(&mut self, tried: Tried, text: &str, is_untold: bool) {
        let is_pasted = tried.is_pasted;
        let unheard = tried.into_unheard();
        if is_pasted || !unheard.is_empty() {
            self.delivery.late.expect(Words {
                text: sanitize(text),
                at: self.now,
                unheard,
                is_pasted,
                is_untold,
                has_landed: false,
            });
        }
    }

    /// Asked under `asked`, the plugin did not say whether the box holds `text`, which goes in
    /// again.
    pub(in crate::conversation) fn box_unknown(&mut self, asked: Vec<String>, text: &str) {
        self.delivery.is_silent = true;
        self.delivery.late.expect(Words {
            text: sanitize(text),
            at: self.now,
            unheard: asked,
            is_pasted: false,
            is_untold: false,
            has_landed: false,
        });
    }

    /// What the box holds may be `text`, or have it in it.
    pub(in crate::conversation) fn may_stand_there(&mut self, text: &str) {
        self.delivery.late.may_stand(text, false, self.now);
    }

    /// An answer nobody waited for any more.
    pub(super) fn answered_late(&mut self, request_id: &str, is_filled: bool) {
        let late = &mut self.delivery.late.0;
        let is_about = |words: &Words| words.unheard.iter().any(|id| id == request_id);
        let Some(at) = late.iter().position(is_about) else {
            return;
        };
        let words = &mut late[at];
        words.unheard.retain(|id| id != request_id);
        words.has_landed |= is_filled;
        if words.unheard.is_empty() && !words.has_landed && !words.is_pasted {
            late.remove(at);
        }
        self.clear_landed();
    }

    /// The CLI took what `row` says.
    pub(super) fn box_was_sent(&mut self, row: &str) {
        self.delivery.own.was_told(row);
        for words in &mut self.delivery.late.0 {
            words.is_untold &= !holds(row, &words.text);
        }
        self.clear_landed();
    }

    /// The same words went in another way: out of the box again. What goes in meanwhile empties it
    /// for itself.
    fn clear_landed(&mut self) {
        if self.delivery.is_going() {
            return;
        }
        let mut landed = Vec::new();
        self.delivery.late.0.retain_mut(|words| {
            if words.is_untold || !std::mem::take(&mut words.has_landed) {
                return true;
            }
            landed.push(Left {
                is_pasted: words.is_pasted,
                ..Left::typed(&words.text)
            });
            // Asked for them more than once, it may put them there again.
            !words.unheard.is_empty()
        });
        for left in landed {
            self.empty_box(&left);
        }
    }
}
