//! Words as they are being said: the first piece of a reply or of thinking adds its row, later
//! ones are appended to it, and whatever comes next ends it, with the whole of it once more.
//! Words that look like an error are held until it is clear which they are.

use cm_chat_proto::limits::{bound_text, cut_bytes};
use cm_chat_proto::{ChatEventBody, ItemBody};

use super::AgyConversation;
use super::stop::Why;
use super::timers::Purpose;
use super::turns::Held;
use crate::agy::attempts::Step;
use crate::agy::failure::{Failure, is_marked, may_be_marked};
use crate::conversation::BlockKind;
use crate::conversation::turn::millis_between;

/// After an error the turn ends at once; where a message waits behind it, never.
const STUCK_MS: u64 = 10_000;
const STUCK_BEHIND_MS: u64 = 1_500;
/// An answer is counted within a few hundredths of a second, and the next one takes longer.
const COUNTED_MS: u64 = 250;

#[derive(Debug)]
pub(super) struct Stream {
    row: String,
    step: Option<String>,
    kind: BlockKind,
    /// The whole text so far, as far as it is kept.
    full: String,
    /// How many of its bytes the row holds.
    shown: usize,
}

impl Stream {
    pub(super) fn bytes(&self) -> usize {
        self.row.len() + self.full.len() + 64
    }

    /// Takes a piece; what of it the row shows.
    fn take(&mut self, piece: &str) -> String {
        self.full.push_str(piece);
        let (in_item, in_full) = self.kind.limits();
        let kept = cut_bytes(&self.full, in_full).len();
        self.full.truncate(kept);
        let shown = cut_bytes(&self.full, in_item);
        let added = shown.get(self.shown..).unwrap_or_default().to_owned();
        self.shown = self.shown.max(shown.len());
        added
    }
}

/// What a row said before another attempt was said in it.
#[derive(Debug)]
pub(super) struct Former {
    row: String,
    body: ItemBody,
    full: Option<String>,
}

/// The id of a step's row of words.
pub(crate) fn row_id(kind: BlockKind, step: &str) -> String {
    match kind {
        BlockKind::Text => format!("text-{step}"),
        BlockKind::Thinking => format!("think-{step}"),
    }
}

impl AgyConversation {
    pub(super) fn on_said(&mut self, kind: BlockKind, step: Option<&str>, words: &str) {
        if !self.turn.holds(kind, step) {
            self.held_is_the_end();
        }
        if self.is_unread_yet() || !self.turn.is_running() {
            let is_known = |step| self.items.contains(&row_id(kind, step));
            let is_new = self.turn.is_new_step(step) && !step.is_some_and(is_known);
            if is_new && self.does_something() {
                self.note_wake();
            }
            if self.is_unread_yet() || !self.turn.is_running() {
                self.said_late(kind, step, words);
                return;
            }
        }
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        // What `agy` itself says of the end is still the better word on it.
        if running.is_given_up && running.held.is_none() && !may_be_marked(words) {
            self.turn.is_told(step);
            return;
        }
        if let Some(held) = &mut running.held {
            if held.step.as_deref() == step && kind == BlockKind::Text {
                held.text.push_str(words);
                if may_be_marked(&held.text) {
                    self.watch_held();
                    return;
                }
                self.release_held();
                return;
            }
            // What it is said under may begin a turn here, behind what was told before this.
            self.held_is_over();
        }
        self.turn.is_told(step);
        let is_going_on = self.is_said_in(kind, step);
        if !is_going_on && kind == BlockKind::Text && may_be_marked(words) {
            self.hold(step, words);
            return;
        }
        self.say(kind, step, words);
    }

    fn is_said_in(&self, kind: BlockKind, step: Option<&str>) -> bool {
        let stream = self.stream.as_ref();
        stream.is_some_and(|stream| stream.kind == kind && stream.step.as_deref() == step)
    }

    fn hold(&mut self, step: Option<&str>, words: &str) {
        self.note_beginning();
        let now = self.now;
        if let Some(running) = self.turn.running_mut() {
            running.held = Some(Held::new(step, words, now));
        }
        self.watch_held();
    }

    /// An error comes whole, and the model's own words piece by piece: the wait begins with each.
    fn watch_held(&mut self) {
        let wait = if self.has_behind() || self.is_unasked() {
            STUCK_BEHIND_MS
        } else {
            STUCK_MS
        };
        self.start_timer(Purpose::Stuck, wait);
    }

    /// The turn was given a message that nobody heard of since.
    fn has_behind(&self) -> bool {
        let mut sent = self.sent.iter();
        sent.any(|sent| sent.is_steer && !sent.is_heard)
    }

    /// It was no error but the model's own words.
    pub(super) fn release_held(&mut self) {
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        if let Some(Held { step, text, .. }) = running.held.take() {
            self.timers.cancel(&Purpose::Stuck);
            self.say(BlockKind::Text, step.as_deref(), &text);
        }
    }

    /// The model does something else than what is held. In a turn whose end nobody says an error was
    /// that end, and what comes is the model called on once more.
    pub(super) fn held_is_the_end(&mut self) {
        if self.is_unasked() && self.turn.holds_error() {
            self.is_over_unsaid();
        }
    }

    /// An answer was counted: what is held, or of the next one that the model gives.
    pub(super) fn count_is_of_next(&mut self) {
        let held = self.turn.held_since();
        if held.is_some_and(|since| millis_between(since, self.now) > COUNTED_MS) {
            self.held_is_the_end();
            if !self.turn.is_running() {
                // It was called on before anything that waits could go.
                self.does_something();
            }
        }
    }

    /// Something else comes behind what is held.
    pub(super) fn held_is_over(&mut self) {
        if self.turn.has_failed_before() {
            self.goes_on_with_next();
        } else {
            self.release_held();
        }
    }

    /// The error the turn ends with, if what is held is one.
    pub(super) fn failure_held(&mut self) -> Option<Failure> {
        let running = self.turn.running_mut()?;
        let held = running.held.take_if(|held| is_marked(&held.text))?;
        Some(self.failure_of(&held.text))
    }

    fn failure_of(&self, words: &str) -> Failure {
        let model = self.controls.running_model();
        Failure::read(words).on_model(model.as_deref())
    }

    /// An error, and the turn does not end: a message went in just before, and `agy` answers it
    /// only once it is stopped. Or nothing went in, and nobody has to say so.
    pub(super) fn stuck_timed_out(&mut self) {
        if !self.turn.is_held() {
            return;
        }
        if self.sent.is_empty() && self.ends_unsaid() {
            self.is_over_unsaid();
        } else {
            self.stop(Why::Stuck);
        }
    }

    fn say(&mut self, kind: BlockKind, step: Option<&str>, words: &str) {
        let counts_come = self.turn.counts_come;
        if self.is_said_in(kind, step) {
            self.write(kind, step, words);
            return;
        }
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        if running.is_given_up {
            return;
        }
        let was_answered = running.has_answered() || running.is_unwoken;
        // One without a name is a step of its own each time.
        let attempt = step.map_or(Step::New, |step| running.attempts.said(step, counts_come));
        match attempt {
            Step::Same => {}
            Step::New => {
                running.rows.clear();
                running.spare.clear();
                running.former.clear();
                if was_answered {
                    // No tool of the turn did anything since, and yet it was called on; or a
                    // subagent's question began the turn.
                    self.note_wake();
                }
                self.tools_go_on_alone();
                self.step_begins(step);
            }
            Step::Again => {
                self.stream_is_over();
                self.said_again();
                self.step_begins(step);
            }
            Step::TooOften => {
                self.give_up();
                return;
            }
        }
        self.write(kind, step, words);
    }

    /// What is said next goes in the rows of what was said last.
    fn said_again(&mut self) {
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        let rows = std::mem::take(&mut running.rows);
        if running.former.is_empty() {
            let entries = rows.iter().filter_map(|(_, row)| self.items.get(row));
            running.former = entries
                .map(|entry| Former {
                    row: entry.item.id.clone(),
                    body: entry.item.body.clone(),
                    full: entry.full.clone(),
                })
                .collect();
        }
        running.spare.extend(rows);
    }

    /// Something else comes, or nothing any more: what was taken for another attempt and is not
    /// proved to be one was an answer.
    pub(super) fn sure_of_words(&mut self) {
        let counts_come = self.turn.counts_come;
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        if running.attempts.worked(counts_come) {
            self.part_from_former();
        } else {
            running.former.clear();
        }
    }

    /// What was said last was no attempt at what came before it: that is put back where it stood,
    /// and the last goes behind it.
    pub(super) fn part_from_former(&mut self) {
        let step = self.stream.as_ref().and_then(|stream| stream.step.clone());
        self.stream_is_over();
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        running.spare.clear();
        let mut former = std::mem::take(&mut running.former);
        let mut rows = std::mem::take(&mut running.rows);
        for (kind, row) in &mut rows {
            let Some(at) = former.iter().position(|former| former.row == *row) else {
                continue;
            };
            let Former { body, full, .. } = former.remove(at);
            let mut now = (body, full);
            self.change_item(row, |entry| {
                std::mem::swap(&mut entry.item.body, &mut now.0);
                std::mem::swap(&mut entry.full, &mut now.1);
            });
            let own = match &step {
                Some(step) => self.free_id(&row_id(*kind, step)),
                None => self.next_item_id("text"),
            };
            let (body, full) = now;
            self.add_row(own.clone(), body, None);
            if full.is_some() {
                self.change_item(&own, |entry| entry.full = full);
            }
            *row = own;
        }
        if let Some(running) = self.turn.running_mut() {
            running.rows = rows;
        }
    }

    /// Puts a piece into the row of its step, which it may begin.
    fn write(&mut self, kind: BlockKind, step: Option<&str>, piece: &str) {
        self.desktop.stream_chars += piece.chars().map(char::len_utf16).sum::<usize>() as u64;
        self.desktop.revision += 1;
        if !self.is_said_in(kind, step) {
            self.stream_is_over();
            self.begin_stream(kind, step, piece);
            return;
        }
        let Some(stream) = &mut self.stream else {
            return;
        };
        let added = stream.take(piece);
        if added.is_empty() {
            return;
        }
        let (row, shown) = (stream.row.clone(), stream.full[..stream.shown].to_owned());
        self.items.change(&row, |entry| {
            entry.item.body = kind.body(shown, None, None);
        });
        self.emit(ChatEventBody::TextAppended {
            id: row,
            text: added,
        });
    }

    fn begin_stream(&mut self, kind: BlockKind, step: Option<&str>, piece: &str) {
        // What stands before a later step is only what parts it from the one before.
        let piece = piece.trim_start();
        if piece.is_empty() {
            return;
        }
        let spare = self.turn.running_mut().and_then(|running| {
            let at = running.spare.iter().position(|(one, _)| *one == kind)?;
            Some(running.spare.remove(at).1)
        });
        let is_new = spare.is_none();
        let row = spare.unwrap_or_else(|| match step {
            Some(step) => self.free_id(&row_id(kind, step)),
            None => self.next_item_id("text"),
        });
        let mut stream = Stream {
            row: row.clone(),
            step: step.map(str::to_owned),
            kind,
            full: String::new(),
            shown: 0,
        };
        let shown = stream.take(piece);
        self.stream = Some(stream);
        if let Some(running) = self.turn.running_mut() {
            running.rows.push((kind, row.clone()));
        }
        let body = kind.body(shown, None, None);
        if is_new {
            self.add_row(row, body, None);
        } else {
            self.change_item(&row, |entry| {
                entry.item.body = body;
                entry.full = None;
            });
        }
    }

    /// Ends the text that is being said, as far as it came.
    pub(super) fn stream_is_over(&mut self) {
        let Some(stream) = self.stream.take() else {
            return;
        };
        let now = self.now;
        let (in_item, in_full) = stream.kind.limits();
        let bounded = bound_text(&stream.full, in_item, in_full);
        self.change_item(&stream.row, |entry| {
            entry.item.body = stream.kind.body(bounded.text, bounded.total, Some(now));
            entry.full = bounded.total.map(|_| stream.full);
        });
    }

    /// Words after the end of their turn: they stand behind it, and begin none.
    fn said_late(&mut self, kind: BlockKind, step: Option<&str>, words: &str) {
        if is_marked(words) {
            let params = self.failure_of(words).params(self.now);
            self.add_told_notice(cm_chat_proto::notice::TURN_ERROR, params, None);
            return;
        }
        let row = step.map(|step| row_id(kind, step));
        let known = row.filter(|row| self.items.contains(row));
        let Some(row) = known else {
            self.write(kind, step, words);
            self.stream_is_over();
            return;
        };
        let now = self.now;
        let (in_item, in_full) = kind.limits();
        self.change_item(&row, |entry| {
            let before = entry.full.take();
            let before = before.or_else(|| {
                crate::conversation::view::shown_text(&entry.item.body).map(str::to_owned)
            });
            let whole = before.unwrap_or_default() + words;
            let bounded = bound_text(&whole, in_item, in_full);
            entry.item.body = kind.body(bounded.text, bounded.total, Some(now));
            entry.full = bounded.total.map(|_| whole);
        });
    }
}
